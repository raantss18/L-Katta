# L Katta — feuille de route

Versions : chaque chiffre va de 0 à 9 ; **0.0.9 → 0.1.0**, **0.9.9 → 1.0.0**.
Une release = un chiffre de plus. Les jalons ci-dessous sont indicatifs.

## Priorités (demandées par Antsa le 2026-11-09, dans cet ordre)

1. **Toutes les bulles se ferment quand on s'occupe d'autre chose** (0.1.5) : la petite
   bulle automatique et celle du clic droit se ferment quand une autre fenêtre ou le bureau
   devient actif, au changement de bureau virtuel, ou quand le pointeur la quitte après
   l'avoir survolée. Limite de Wayland : un clic *dans* la fenêtre déjà active n'est pas
   visible sans prendre le clavier (ce qu'une bulle automatique ne fait jamais).
2. **Lire l'écran** (0.1.5) : capture sur demande (portail ou spectacle), modèle de vision,
   « explique-moi ce qui est à l'écran / cette erreur » ; texte de la fenêtre active.
3. **Notifications et presse-papiers** (0.1.6) : résumer les notifications reçues ;
   traduire, résumer, corriger, expliquer le dernier texte copié d'un clic.
4. **Système plus robuste, mémoire de discussion** (0.1.7) : idées reprises de mi-saina et
   de Tontolo (voir docs/MEMOIRE.md une fois l'étude faite) : souvenirs durables, résumés
   des longues discussions, rappel des échanges pertinents, reprise après coupure.
   ✔ fait (0.1.5) : fiche, souvenirs, rappel par le sens, garde-fous, moteur robuste, suite des
   réponses coupées, messages en attente.
5. **Version Android à étudier** (réflexion écrite d'abord, docs/ANDROID.md) : ce qui a
   du sens sur un téléphone, ce qui n'en a pas, technique possible, coût.

## À faire quand Antsa est devant l'ordinateur

- [ ] Re-signer le dépôt Flatpak 0.4.0 (`tool/depot-flatpak.sh`, phrase de passe GPG d'Antsa),
      puis joindre flatpak-depot.tar.gz à v0.4.0 : le site sert encore le dépôt 0.3.9
      (accord d'Antsa le 2026-12-10)

## En cours (demandé par Antsa le 2026-12-08), par ordre de travail

Choix d'Antsa : les quatre familles d'administration (état, services, alimentation, journal et
processus) ; droits d'administrateur par le mot de passe tapé à chaque fois dans le terminal
partagé (rien d'installé) ; un appareil lié peut **voir et agir** par défaut, chaque action
confirmée sur l'appareil où l'on est ; en plus : ronde du maki, envoi de fichier,
presse-papiers à la demande, tableau de bord. Conception : docs/ADMIN.md.

1. **Bulle à taille fixe, redimensionnable** — src/mascot/draw.rs, mod.rs
   - [x] Une seule taille pour toutes les sections (discussion, réglages, historique, modèles,
     terminal) ; le contenu défile dedans (420 × 500 au départ)
   - [x] Redimensionner en tirant un bord (gauche, droite, bord libre) ; taille gardée
     (`[maki] bulle_taille`), bouton « Taille d'origine » dans Réglages → Apparence
   - [x] Le terminal prend la taille de la bulle (colonnes et lignes recalculées)
   - [ ] Essai à l'écran, à la souris (Wayland et X11 : même code, vérifié par images et tests
     seulement)
2. **Clic droit : les résumés de notifications** — src/mascot/mod.rs, src/notifs.rs
   - [x] La bulle du clic droit montre les trois derniers résumés et alertes (bulle plus large)
   - [ ] Essai à l'écran
3. **Administration d'un ordinateur** (ici d'abord, puis à distance) — src/admin.rs
   - [x] 3a. État : processeur, mémoire, disques, température, batterie, durée d'allumage,
     mises à jour en attente (reprend src/sante.rs)
   - [x] 3b. Services : systemd (utilisateur et système, en panne d'abord) ; services web
     déclarés avec sonde HTTP locale, comme Sampana (lus aussi de Sampana s'il est installé)
   - [x] 3c. Démarrer, arrêter, relancer un service (accord ; service système : terminal + sudo)
   - [x] 3d. Alimentation : verrouiller, veille, redémarrer, éteindre (accord)
   - [x] 3e. Journal : dernières erreurs, expliquées par le maki
   - [x] 3f. Processus : les plus gourmands ; en arrêter un (accord, jamais le maki ni la session)
   - [x] 3g. Outils du modèle (`etat_machine`, `services`, `journal`, `processus`, `alimentation`)
     et commandes `/etat`, `/services`, `/journal` (plus `service_agir`, `arreter_processus`,
     `/processus`)
   - [ ] 3h. Essai réel des actions sur une vraie session (relancer un service, veille, éteindre,
     arrêter un programme) : seuls leurs contrôles ont été essayés
   - [ ] 3i. `sante::check_disk` se tait quand `df` rend le code 1 (un montage d'AppImage mort
     suffit) : reprendre la lecture tolérante de `admin::sortie_df`
4. **Étape 5a** (en parallèle, branche `liaison-crate`) : crate `lkatta-liaison`
   - [x] Fusionné dans main le 2026-12-08 ; appairage et canal essayés contre l'AppImage 0.3.8
     publiée, dans les deux sens, entre deux profils de ce PC
   - [ ] Essai réel avec le portable ; construction Flatpak et AUR avec l'espace de travail (à la
     prochaine publication)
5. **Administration à distance** — src/distance.rs, message `admin` de la liaison ✔ (2026-12-08)
   - [x] 5.1 Voir l'état, les services, le journal, les processus d'un appareil lié
     (`/etat portable`, `/services portable`…, outils du modèle avec `appareil`, `lkatta liaison admin`)
   - [x] 5.2 Agir à distance, accord sur l'appareil qui demande ; tout est recontrôlé sur la cible
     (réglage `[liaison] administration` : `agir` par défaut, `voir`, `non` ; règles strictes) ;
     droits d'administrateur par le terminal partagé
   - [x] 5.3 Réveil par le réseau : adresses MAC gardées quand l'appareil est vu (`/reveille portable`)
   - [x] 5.4 Chaque action faite à distance est notée au journal de la liaison et montrée sur la cible
   - [x] Essayé entre deux profils de ce PC (vues, action refusée et acceptée, niveaux voir / non)
   - [ ] Essai réel avec le portable : relancer un service système avec le mot de passe tapé ici,
     veille, extinction, réveil par le réseau (jamais essayés pour de vrai)
   - [ ] Réglage par appareil (aujourd'hui : le même pour tous les appareils liés)
6. **Tableau de bord** (`/appareils`, outil `appareils_lies`, `lkatta liaison tableau`)
   - [x] Tous les appareils en même temps : état en une ligne, services en panne (en texte)
   - [ ] Vue dessinée dans la bulle (cartes par appareil, boutons d'action)
7. **Ronde du maki** ✔ : toutes les 15 min ; ne répond plus depuis 36 h, service tombé, disque à
   90 %, plus de 95 °C ; chaque souci dit une fois (`[liaison] ronde`)
   - [ ] Essai sur la durée avec le portable
8. **Envoyer un fichier** à un appareil lié (glisser sur la bulle, accord à l'arrivée) — src/envoi.rs
   - [x] Fichiers joints à la bulle (trombone, glisser-déposer) puis `/envoie <appareil>` ; outil
     `envoyer_fichier` (accord Oui / Non, règles de chemins des autres outils, liens résolus) ;
     `lkatta liaison envoyer <appareil> <fichier>…`
   - [x] Offre sans contenu (nom, taille, condensé BLAKE2s), accord à l'arrivée (2 minutes : bulle
     « Accepter / Refuser », `/accepte`, `/refuse`, ou au clavier avec `lkatta liaison ecouter`),
     morceaux de 192 Kio, taille et condensé vérifiés
   - [x] À l'arrivée : téléchargements → « L Katta », nom nettoyé, jamais écrasé (« (2) »), fichier
     `.part` puis posé, droits 644, limite `[liaison] fichier_max_mo` (2 Go), place libre vérifiée,
     partiel effacé (refus, coupure, délai), un transfert à la fois par appareil, réglage
     `[liaison] fichiers` ; jamais ouvert, bulle avec « Ouvrir le dossier »
   - [ ] Essai réel entre deux machines, et clics dans la bulle (vérifié par essais automatiques seulement)
   - [ ] Plusieurs fichiers : un accord par fichier pour l'instant (un accord pour le lot à étudier) ;
     `/envoie` ajouté à `/aide` à la fusion
9. **Presse-papiers à la demande** (« envoie ce que j'ai copié au portable » ; jamais de secrets) — src/envoi.rs
   - [x] `/envoie <appareil>` sans fichier joint ; outil `envoyer_presse_papiers` (accord avec le
     début du texte) ; jamais automatique, 256 Kio au plus, texte seulement
   - [x] Jamais un secret : `clipboard::secret`, `souvenirs::masquer` et l'indice des gestionnaires
     de mots de passe, au départ ; revérifié à l'arrivée
   - [x] À l'arrivée : réglage `[liaison] presse_papiers`, texte rangé dans l'historique (/presse),
     bulle « Texte reçu de … » avec « Copier » ; le presse-papiers n'est jamais remplacé en silence
   - [ ] Essai réel entre deux machines
11. **Tableaux Markdown** ✔ (2026-12-08) : colonnes alignées dans la bulle, filets ignorés
12. **Accords** ✔ (2026-12-08, demande d'Antsa) : lire, lister, ouvrir et créer du neuf sans
    question ; supprimer, remplacer, modifier le système : toujours demandé
    - [ ] Les jokers (`ls *.pdf`) demandent encore l'accord (garde contre le contournement des
      chemins interdits) : à assouplir pour `ls` seulement si ça gêne
10. **App Android : un assistant à part entière** (demande d'Antsa du 2026-12-08, conception
    refaite dans docs/ANDROID.md) : il administre Android sous supervision, avec la bulle du
    bureau dans une fenêtre flottante ; modèle gratuit sur l'appareil et modèles des ordinateurs
    liés ; mails par les notifications et par un ordinateur lié ; pouvoir par paliers
    - [ ] 6a. Crates `lkatta-coeur` (cerveau, moteur, tri…) et `lkatta-bulle` (chat, dessin),
      trait `Hote` ; bureau inchangé
      - [x] 6a-1 (2026-12-09) : crate `lkatta-coeur` avec le trait `Hote` (chemins de l'hôte, sinon
        XDG) ; y vivent langues (`t!` et tables), Markdown, chemins, dates, rappels, à-faire,
        échéances, web, agenda, conseils, sémantique. Se construit pour Android
        (`tool/android-coeur.sh`).
      - [x] 6a-2 (2026-12-09) : configuration, espèces du maki et compte mail dans le cœur ;
        `Hote` aux méthodes facultatives (fichiers système, programmes de la machine) ; le bureau
        installe `hote::Bureau` (Flatpak) ; fonction `essais` pour la langue figée des tests
      - [x] 6a-3 (2026-12-09) : cerveau, moteur, flux, numéro des demandes, mémoire, souvenirs,
        recherche approfondie, tri et stockage des notifications, clés ; `Hote` donne les outils,
        les consignes, les commandes et le trousseau de la plateforme ; essai réel : le cerveau du
        cœur lit un fichier par l'outil Linux du bureau (Ollama local)
      - [x] 6a-4a (2026-12-09) : crate `lkatta-bulle` avec le maki (comportement, dessin) et la
        saisie de texte ; fils de discussion et `Entry` dans le cœur ; construit pour Android
      - [x] 6a-4b (2026-12-09) : la bulle de discussion. Dessin (`draw.rs`) et état (`etat.rs` :
        actions, champs, sélecteurs, panneau, historique) dans lkatta-bulle ; le dessin lit le
        trait `Vue` (la `Chat` du bureau l'implémente) et le terminal par le trait `Terminal` ;
        onglets propres au bureau dans src/mascot/onglets.rs. Aperçus comparés avant/après : rendu
        identique (seules l'heure et l'empreinte tirée au hasard varient, comme avant)
      - [x] 6a-5 (avec 6b-1) : Android a son contrôleur (`apps/lkatta-android/src/discussion.rs`,
        qui implémente `Vue`) ; la logique du bureau reste dans src/chat.rs. Ce qui se révélera
        commun aux deux remontera dans lkatta-bulle quand Android aura ses réglages (6b-2)
    - [ ] 6b. Coquille Android, maki au bord de l'écran, bulle du bureau, moteur gratuit (AVD `lkatta_tab`)
      - [x] 6b-1 (2026-12-09) : APK sans Gradle (`tool/android-apk.sh`), coquille Java, la bulle du
        bureau en plein écran avec le maki en bas, clavier d'Android, glisser, discussion avec le
        moteur gratuit, accord Oui/Non, arrêt, choix du modèle, historique des fils, thème sombre
        d'Android. Essayé sur l'AVD `lkatta_tab` (tablette). Le moteur rafraîchit maintenant son
        catalogue avant la première question (il restait sur la liste embarquée, périmée, hors
        démon : `lkatta demander` et Android)
      - [x] 6b-2 (2026-12-09) : le maki flottant au bord de l'écran (service `Flottant`, fenêtre
        `MakiVue` ; glisser d'un bord à l'autre, hors des gestes « retour » d'Android), la bulle
        par-dessus les autres applis (à côté du maki sur tablette, feuille du bas sur téléphone,
        un appui ailleurs la ferme), les réglages d'Android (Toi, Apparence, À propos ; onglets
        par `Vue::onglets`), « Touche ici pour écrire » (`Vue::tactile`), le trombone (sélecteur
        d'Android, copies de 16 Mo au plus, `lkatta_coeur::pieces`). Essayé sur `lkatta_tab`
        (tablette, puis taille de téléphone)
      - [x] 6b-3 : le maki du bord se cache en plein écran (vidéo, jeu) et pendant un appel
        (sonnerie comprise ; la bulle se ferme) ; notification dans la langue choisie dans les
        réglages ; réglages communs au bureau et à Android dans `lkatta_bulle::reglages`.
        Essayé sur `lkatta_tab` (2026-12-10)
      - [ ] Essai sur une vraie tablette (aucune joignable en débogage le 2026-12-10)
    - [ ] 6c. Liaison : appairage, Keystore, ordinateurs (parler, administrer, terminal, fichiers), `abonner`
      - [x] 6c-1 : identité gardée par l'Android Keystore (AES-GCM, noBackupFilesDir), onglet
        « Appareils » (rejoindre par adresse et code, code de vérification, Tester, Retirer),
        pastille « sur : … », questions au maki d'un ordinateur lié avec ses demandes d'accord ;
        côté demandeur commun au bureau (`lkatta_coeur::distant`) ; le bureau n'appelle plus
        les tablettes pour les notifications. Essayé sur `lkatta_tab` avec un profil d'essai du
        bureau (2026-12-10)
      - [x] 6c-2 : terminal de l'ordinateur suivi ici (réponses, mot de passe en points),
        administration en lecture (`/appareils`, `/etat`, `/services`, `/journal`, `/processus` ;
        agir passe par son maki, avec accord ici), envoyer fichiers et texte copié vers un
        ordinateur. Code commun : `lkatta_coeur::envoi`, `lkatta_coeur::vues`,
        `lkatta_bulle::emule`. Essayé sur `lkatta_tab` avec un profil d'essai du bureau (2026-12-10)
      - [x] 6c-2b : code QR par l'appareil photo (`Scan.java`, Camera2 ; décodeur `rqrr` en Rust,
        téléchargé avec l'accord d'Antsa) ; essayé sur `lkatta_tab` avec une image du code
        montré par un profil d'essai du bureau (2026-12-11)
      - [x] 6c-2c : recevoir sur la tablette fichiers et texte d'un ordinateur : gardés par
        l'ordinateur (`colis.json`, 12 h), relevés avec les notifications (`colis`, `prendre`,
        `laisser`), « Le copier ? » / « L'accepter ? » dans la bulle, rangés dans
        Téléchargements › L Katta (MediaStore) ; envoi depuis la tablette jusqu'à 2 Go.
        Essayé sur `lkatta_tab` (2026-12-11) : 1,4 Mo reçu identique, refus, texte copié,
        20 Mo envoyé à l'ordinateur identique
      - [ ] Essayer « Envoyer le texte copié » sur une vraie tablette (presse-papiers de
        l'émulateur non rempli par adb)
      - [x] 6c-3 : notifications des ordinateurs relevées par la tablette (elle n'écoute pas) :
        boîte par appareil sur l'ordinateur (12 h, 100 au plus), `releve` → `notifs` → `recu` ;
        Android relève toutes les 2 minutes tant que l'app vit (`Releve.java`) et montre une
        notification d'Android. Essai : `lkatta liaison ecouter <texte>`. Essayé sur `lkatta_tab`
        (2026-12-10)
    - [x] 6d. Notifications d'Android : écoute, tri, résumés (fait avec A4, 2026-12-12) ;
          reste `/notifs` dans la discussion (en parler au modèle, à la demande seulement)
    - [ ] 6e. Messages : répondre aux notifications, SMS, message préparé, contacts (accord à chaque envoi)
    - [ ] 6f. Réglages, alarmes, état de l'appareil, apps
    - [ ] 6g. Fichiers : recherche, lecture, résumé, ménage
    - [ ] 6h. Mails et agenda
    - [ ] 6i. Assistant par défaut, tuile, partage, sélection de texte
    - [x] 6j. APK signé par la clé de l'app (`tool/android-cle.sh`, copie sur le NAS), joint aux
      versions par `tool/publier.sh` (même numéro que le bureau, dans SHA256SUMS signé), mise à
      jour vérifiée dans l'app (Réglages › À propos), bloc Android du site. Essayé sur
      `lkatta_tab` avec une fausse version locale (2026-12-11). Reste : publier la première
      version qui joint l'APK (avec l'accord d'Antsa)
    - [ ] 7. Palier 2 : service d'accessibilité, garde-fous, revue de sécurité d'abord
    - [ ] À trancher : la tablette d'essai ; téléphone ou tablette d'abord

## App en trois sections, et fonctions de KDE Connect / Syncthing (demandé par Antsa le 2026-12-11)

Pourquoi : la discussion de l'app est trop chargée (arrivées de fichiers, notifications, états
des ordinateurs s'y mélangent aux questions). Et L Katta doit faire ce que font KDE Connect,
Syncthing et les outils du même genre, en plus intelligent, sur la liaison chiffrée qui existe
(docs/LIAISON.md), sans serveur. Réponses d'Antsa (2026-12-11) : Code = piloter l'ordinateur
ET fichiers de la tablette ; Notifications = ordinateurs liés, fichiers et textes reçus,
notifications de la tablette, état des appareils ; les quatre familles de fonctions sont
voulues ; dossiers : piloter Syncthing s'il est là, sinon synchro intégrée.

Ordre proposé (à confirmer par Antsa ; après 6j, qui touche les mêmes fichiers) :

- [ ] A. Trois sections dans l'app : Discussion, Code, Notifications
  - [x] A1. Troisième section « Notifications » en haut de la bulle (« Notifs » sur un
        téléphone), avec le nombre de lignes pas encore vues ; les notifications des
        ordinateurs liés, les accords « L'accepter ? » / « Le copier ? » et la suite des
        réceptions y sont rangés avec leur heure, plus dans la discussion (journal `avis.json`,
        200 lignes). Essayé sur `lkatta_tab` (2026-12-11). Fini le 2026-12-11 : état de chaque
        ordinateur lié en tête (redemandé chaque minute tant que la section est ouverte),
        « Tout effacer », titre propre à la section. Reste : les envois en cours.
  - [x] A2. Code : la section Code de la tablette parle au côté Code du maki d'un ordinateur
        lié (pastille « sur : … » pour en changer), dans un projet de là-bas (`/dossier`,
        Historique › projets et « autre dossier ») ; l'ordinateur vérifie le dossier
        (`dossier_demande`). Chaque section a ses fils. Essai réel le 2026-12-11 (émulateur +
        profil d'essai, modèle local) : question partie, réponse reçue, dossier de travail
        bien celui du projet. Pas vu pendant l'essai : une demande d'accord (le petit modèle
        local n'a appelé aucun outil d'écriture) ; ce chemin est celui de 6c, déjà essayé.
        À revoir : sur la section Code, la pastille du modèle montre encore le choix de la
        tablette alors que c'est le modèle de l'ordinateur qui répond.
  - [x] A3. Temps réel : connexion gardée ouverte avec l'ordinateur tant que l'app vit (au lieu
        du relevé toutes les 2 minutes) ; mesurer la batterie. Fait le 2026-12-12 : canal de
        `veille` (docs/LIAISON.md), signal dès qu'une notification ou un colis attend, contenu
        toujours par `releve` / `colis`. Essai sur lkatta_tab : texte arrivé en 1,1 s (maki au
        bord) et 8 s (envoyé par `lkatta liaison envoyer`, colis relus toutes les 10 s) ;
        reconnexion après redémarrage de l'ordinateur en 4,8 s. Coût : environ 100 octets par
        2 minutes (un battement), fils de veille et de relevé sous 30 ms de processeur en
        15 minutes.
    - [x] Limite d'Android : sans le maki au bord (service au premier plan), l'app est gelée
          peu après avoir quitté l'écran ; ni veille ni relevé ne tournent alors, tout arrive
          à sa réouverture. Choix d'Antsa (2026-12-12) : proposer le maki au bord. Fait : juste
          après chaque appairage, la bulle le propose (Oui / Non, `Arrivee::Bord`), jamais
          s'il y est déjà ; « Oui » ouvre la page d'Android si la permission manque. Essai
          sur lkatta_tab : proposition, page d'Android, retour avec le maki au bord, texte
          arrivé en 3,7 s bulle fermée.
    - [ ] Dessin : bulle ouverte, le fil principal prend environ 20 % d'un cœur sur
          l'émulateur (rendu logiciel) ; maki seul au bord, environ 2,5 %. À mesurer sur une
          vraie tablette, puis réduire (ne redessiner que ce qui change).
  - [x] A4. Notifications de la tablette triées par le maki (= 6d ; autorisation « accès aux
        notifications » d'Android). Fait le 2026-12-12 : `Ecoute.java` (service d'écoute,
        actif seulement avec l'accès donné dans Android : Réglages › Toi › « Autoriser… »),
        tri du bureau (`apps/lkatta-android/src/ecoute.rs`) : l'urgent (rendez-vous, mail,
        appel, alarme, panne) tout de suite dans la section Notifications, le reste en un
        résumé toutes les `[notifs] minutes`, sans modèle. Rien ne quitte l'appareil ; codes
        de connexion masqués, aussi sur le disque. Essai sur lkatta_tab : accès accordé par
        la page d'Android, notifications postées par `cmd notification post` : urgentes tout
        de suite, résumé arrivé à l'heure, l'app en arrière-plan. Constat : avec cet accès,
        Android ne gèle plus l'app hors de l'écran (`isFrozen=false`), même sans maki au
        bord ; la veille de A3 marche alors aussi.
    - [ ] Option « s'en occuper à ma place » (comme `[notifs] gerer` du bureau) : retirer de
          la barre d'Android ce qui n'est pas urgent et ne garder que le résumé. À décider
          avec Antsa (le service le permet, rien n'est retiré aujourd'hui).
  - [x] A6. Fils rangés (demandé par Antsa le 2026-12-12 : « le fil est saturé et mélangé ») :
        colonne des fils de la section à gauche sur tablette (un appui pour basculer, « + Nouveau
        fil », « Tout l'historique » en bas ; repliée sur téléphone), fil allégé (aide de la
        section, accords donnés, envois, choix du modèle, « Arrêté » : dans une ligne d'état
        au-dessus de la saisie, qui s'efface après 12 s ; le fil garde questions, réponses,
        étapes et erreurs), pastilles de non-lus (point sur le fil, nombre sur Chat / Code).
        Changer de fil pendant une réponse ne l'arrête plus : elle continue en arrière-plan
        et arrive dans son fil (`EnFond`, `demandes::arreter_numero`) ; un accord demandé
        entre-temps attend dans son fil (point rouge). Essayé sur lkatta_tab le 2026-12-12.
  - [x] A5. Code sur les fichiers de la tablette (dossier choisi par la personne). Choix
        d'Antsa (2026-12-12) : « accès à tous les fichiers » d'Android, le maki se limitant par
        son code au dossier choisi (`fichiers.rs`, `Dossier.java`). Fait le 2026-12-12, essayé
        sur lkatta_tab avec un modèle Ollama local (les modèles gratuits étaient au quota) :
        lecture, accord, fichier modifié, ancienne version gardée. Reste : l'en-tête montre
        « 📁 ~ » dans la section Code de la tablette tant qu'aucun dossier n'est choisi.
- [ ] B. Presse-papiers partagé : ce qui est copié sur un appareil se colle sur l'autre, jamais
      un secret (`secret`). Limite d'Android : une app ne lit le presse-papiers que lorsqu'elle
      est à l'écran ; de la tablette vers l'ordinateur, ce sera donc à l'ouverture de la bulle
      ou par le menu Partager.
- [ ] C. Le téléphone sur l'ordinateur : batterie et état, faire sonner l'appareil, ses
      notifications dans la bulle du bureau (après A4), SMS lus et réponse depuis le clavier
      (= 6e, accord à chaque envoi)
- [ ] D. Télécommande : médias de l'ordinateur (MPRIS), verrouiller, puis pavé tactile et
      clavier (portail RemoteDesktop sous Wayland ; essais sans jamais injecter de touches sur
      la session d'Antsa)
- [ ] E. Dossiers synchronisés
  - [ ] E1. Piloter Syncthing s'il est installé (le régler, le surveiller, expliquer ses conflits)
  - [ ] E2. Synchro intégrée, par étapes : un sens d'abord (photos de la tablette vers
        l'ordinateur), puis deux sens (index, reprise, conflits expliqués au lieu de copies en
        double, Wi-Fi et charge, jamais les secrets)

## Repli local rapide et fiable, d'après Colibrì (demandé par Antsa le 2026-12-11)

Colibrì (Vincenzo Fornaro, github.com/JustVugg/colibri, Apache-2.0) : moteur local qui traite
carte graphique, mémoire vive et disque comme une seule mémoire à étages ; ce qui sert le plus
reste au chaud (appris de l'usage), le reste est lu à la demande, la suite est préchargée
pendant que le calcul en cours tourne, et l'emplacement change la vitesse, jamais la réponse.
Aujourd'hui, notre repli (crates/lkatta-coeur/src/moteur.rs, src/local.rs) essaie le modèle
local EN DERNIER, après les échecs en ligne (jusqu'à 200 s perdues), et à froid (Ollama charge
le modèle à ce moment-là). Priorité d'Antsa : vitesse et fiabilité. À faire après le bloc A :

- [x] F1. Hors ligne : aller droit au modèle local (réseau testé avant la chaîne, état gardé),
      au lieu d'attendre les échecs en ligne. Fait le 2026-12-12 : `moteur::en_ligne_vite`
      (deux résolveurs essayés en même temps, 1,5 s au plus ; état gardé une minute en ligne,
      15 s hors ligne, noté aussi à chaque réponse en ligne), `ordonner` met les modèles locaux
      en tête hors ligne (les modèles en ligne restent derrière), `Brain::engines` fait de même
      pour les moteurs configurés sur 127.0.0.1 / localhost. Réseau regardé seulement s'il y a
      un modèle local. Essai : `unshare -rn` sur le binaire d'essai (`sans_reseau_reel`,
      ignoré) : hors ligne vu tout de suite, second appel sans attente.
- [x] F2. Préchargement (le « lookahead » de Colibrì) : dès le premier signe de peine en ligne
      (échec, premier mot qui tarde, réseau perdu), charger le modèle local en parallèle, pour
      qu'il soit chaud quand son tour vient. Fait le 2026-12-12 : `moteur::precharger`
      (`/api/generate` sans texte, `keep_alive` 10 min, une fois par modèle toutes les 4 min),
      appelé après un échec en ligne ou par `Guet` (premier mot au-delà de
      `PREMIER_MOT_TARDE`, 8 s ; F5 le mesurera). Garde `faut_precharger` : jamais si un
      autre modèle de discussion est chargé dans Ollama (constaté pendant le travail :
      `phi4-reasoning-plus:14b` occupait la carte graphique pour un autre outil), ni si la
      mémoire libre ne tient pas le modèle. Pas d'essai réel du chargement (il aurait délogé
      ce modèle) : tests du guet et de la garde.
- [x] F3. Course : si le premier mot en ligne tarde plus que le délai mesuré sur cette
      machine, lancer le local en même temps et garder le premier qui écrit ; l'autre est
      arrêté. Jamais pour une demande avec outils déjà lancés deux fois. Fait le 2026-12-12 :
      `moteur::essayer` (un modèle) et `courir` (deux fils, `Signal::Mot` / `Fin` ; le perdant
      s'arrête par `demandes::abandon_si`, son message n'est jamais rendu : les outils ne
      sont lancés qu'une fois, ceux du gagnant). Délai : `premier_mot` (moyenne glissante de
      l'attente du premier mot en ligne, dans moteur-etats.json) × 2,5, entre 4 et 20 s, 8 s
      sans mesure ; sert aussi au préchargement de F2. Sur secteur seulement (`sur_secteur`,
      /sys/class/power_supply ; sans batterie = secteur) et si le local a la place
      (`place_pour_local`, mêmes règles que F2) ; sinon F2. Essai :
      `XDG_DATA_HOME=$(mktemp -d) cargo test -p lkatta-coeur course -- --ignored` (deux faux
      fournisseurs : en ligne lent → le local gagne ; en ligne rapide → le local ne part pas).
      Pas encore essayé avec un vrai Ollama (il servait un autre modèle pendant le travail).
- [x] F4. Au chaud selon l'usage (le « hot set ») : garder le modèle en mémoire seulement
      quand il va servir (réseau douteux, heures où il a servi), le rendre sinon ; jamais si
      la mémoire libre manque (garde.rs). Fait le 2026-12-12 : `moteur::entretenir_local`,
      appelé toutes les 10 min par le démon (src/daemon.rs). Usage par heure (`heures`, +1 par
      réponse locale, le reste ×0,95 ; l'heure suivante compte aussi) et dernière peine en
      ligne (`peine` : échec, réseau coupé, premier mot qui tarde), dans moteur-etats.json.
      `garder_chaud` : place (règles de F2 ; déjà chargé = place si plus de 512 Mo libres)
      ET (peine depuis moins de 30 min OU usage ≥ 1,5) → chargé pour 15 min ; sinon rendu
      (`keep_alive` 0), seulement s'il a été chargé par L Katta (`charges_par_nous`) et
      qu'aucune demande n'est en cours. Essai `entretien_reel` (ignoré) sur le vrai Ollama
      qui servait un autre modèle : rien chargé, rien rendu. La mémoire libre se lit dans
      /proc/meminfo (garde.rs ne surveille que le maki lui-même).
- [x] F5. Mesurer au lieu de supposer : temps de chargement à froid, mots par seconde à chaud,
      mémoire prise, sur CETTE machine ; choisir le modèle et ses réglages (part sur la carte
      graphique, taille du contexte) d'après ces mesures et la mémoire libre du moment. Fait
      le 2026-12-12 : `moteur::Mesure` par modèle local dans moteur-etats.json (premier mot à
      froid / à chaud selon `/api/ps` avant l'envoi, morceaux par seconde, mémoire et part sur
      la carte graphique lues dans `/api/ps` après la réponse), `choisir_local` /
      `local_du_moment` : déjà chargé d'abord, sinon un modèle dont la part en mémoire vive
      (mesurée, sinon la taille du fichier) tient dans la mémoire libre ; trop lent (< 3
      morceaux/s) écarté tant qu'un autre convient. Sert à la chaîne (un seul local, sauf
      choisi exprès) et à l'entretien de F4. Essai `choix_reel` (ignoré, lecture seule).
  - [ ] Reste : les réglages (part sur la carte graphique `num_gpu`, contexte `num_ctx`)
        demandent l'API propre d'Ollama (`/api/chat`, `options`) ; l'API compatible OpenAI ne
        les prend pas. Contexte raccourci côté L Katta : F6.
- [x] F6. Contexte court pour le local : historique résumé, moins d'outils, pour répondre vite.
      Fait le 2026-12-12 : `moteur::alleger`, appliqué dans `essayer` (modèle local du
      moteur intégré, course comprise) et dans `Brain::try_engine` (moteurs configurés sur
      la machine). Historique : `BUDGET_LOCAL` 12 000 caractères (contre 48 000), tours
      entiers par `Brain::ajuster` ; les 6 dernières questions omises rappelées en une ligne
      à la fin des consignes (résumé sans modèle) ; résultats d'outils coupés à 3 000
      caractères. Outils : 12 au plus (déjà appelés d'abord, puis mots communs entre la
      description et la question), ordre d'origine gardé. Pas d'essai sur un vrai modèle
      (Ollama servait un autre modèle) ; à mesurer ensuite avec les mesures de F5.
- [x] F7. Fiabilité : essai du modèle après installation, délai de garde sur le premier mot,
      reprise des téléchargements, et toujours dire quel modèle a répondu (jamais de repli
      silencieux vers un modèle plus faible). Fait le 2026-12-12 : `local::essayer` après
      `telecharger` (`/api/chat` court, modèle rendu ensuite sauf s'il était déjà chargé),
      `local::tirer` reprend 3 fois (15 s d'écart ; pas pour un nom inconnu ni un disque
      plein, `reprendre_apres`), garde du premier mot local = 3 × l'attente à froid mesurée
      (60 à 240 s, `garde_premier_mot_local`), et `moteur::repli` / `texte_repli` : étape
      « repli » dans le fil quand le local répond à la place des modèles en ligne, ou un autre
      modèle à la place de celui choisi exprès, ou un autre moteur configuré
      (`Brain::complete`). Pas d'essai réel (Ollama servait un autre modèle).
- [x] F8. Colibrì comme moteur local facultatif (étude du 2026-12-11, essai réel le
      2026-12-13, proposé dans les réglages le 2026-12-19) :
  - Il sert une API compatible OpenAI sur `http://127.0.0.1:8000/v1` (`coli serve` ;
    `/v1/chat/completions` en flux, `/v1/models`, outils sur presque tous ses moteurs) : il se
    branche donc comme Ollama, par un fournisseur local de plus dans `moteur.rs`.
  - Ses petits modèles tiennent dans notre cible : `bonsai-4b` (1,2 Go, 3 à 4 Go de mémoire),
    `bonsai-9b` (2,6 Go, 4 à 6 Go). Le README dit aussi « 8 Go de mémoire au moins, 22 Go de
    disque pour le plus petit modèle » : contradiction à lever par un essai.
  - Installation : `git clone` + `./start-here.sh` (compile, ou télécharge un binaire),
    modèles dans `~/colibri-models`, téléchargements repris. Seuls ses modèles et les GGUF
    des architectures qu'il connaît marchent.
  - [x] F8a. Reconnaître un Colibrì déjà lancé (adresse réglable ; le port 8000 sert à bien
        d'autres programmes : vérifier la réponse de `/v1/models` avant de s'en servir). Fait
        le 2026-12-12 : réglage `colibri` (« auto » = http://127.0.0.1:8000/v1, une adresse,
        « non »), `moteur::colibri_reconnu` (liste OpenAI + marque : `owned_by` colibri ou
        modèles « bonsai » ; à une adresse choisie exprès, la liste suffit), fournisseur
        `colibri_local` (modèles locaux, donc repli, course et contexte court de F1-F6).
        Constat sur la machine d'Antsa : le port 8000 est pris par un uvicorn (404 sur
        `/v1/models`), bien écarté. Les mesures de F5 et l'entretien de F4 restent propres à
        Ollama (`/api/ps`).
  - [x] F8b. Essai réel sur la machine d'Antsa (téléchargement à accorder : dépôt + un petit
        modèle), mesures à froid et à chaud contre Ollama, vérifier la licence et les outils.
        Fait le 2026-12-13 (accord d'Antsa) dans ~/essais/colibri (HOME d'essai, port 8011) :
        - Licence Apache-2.0 (moteur et Ternary-Bonsai). Disque : dépôt 83 Mo + bonsai-4b
          1,2 Go ; les « 22 Go » du README visent ses gros modèles MoE, pas bonsai.
        - `coli setup --model bonsai-4b --yes --no-start --no-browser --port 8011` : moteur
          compilé avec CUDA (RTX 4060, CUDA 13.5) en quelques minutes, modèle téléchargé avec
          reprise. Le moteur `qwen36` prend 1,5 Go de mémoire vive ; il a tourné sur le
          processeur (la carte était remplie par phi4-reasoning-plus, chargé par un autre outil).
        - Même script de mesure (flux, température 0) : bonsai-4b sous Colibrì, premier mot
          0,76 s juste après le démarrage (modèle chargé au lancement du serveur), 0,01 s à
          chaud, ~29 morceaux/s, appel d'outil natif (`meteo`). phi4-mini sous Ollama (sur la
          carte) : 22,3 s à froid, 0,12 s à chaud, ~80 morceaux/s, outil écrit en texte, pas
          appelé. Qualité : les deux se trompent sur les lémuriens (petits modèles).
        - Par L Katta (réglage `colibri` = adresse d'essai) : reconnu (`owned_by` « colibri »,
          id `ternary-bonsai-2-4b-colibri`), réponse par `moteur::complete`. Les mesures de F5
          valent maintenant pour tout local (premier mot et débit ; mémoire par Ollama seul) :
          0,27 s, 27 morceaux/s.
        - Pièges pour F8c : `coli start` relance `coli web`, qui OUVRE LE NAVIGATEUR (ici l'app
          ChatGPT, fermée par son PID) : n'utiliser que `coli serve`, jamais `coli web`. Le
          port 8000 par défaut est souvent pris : choisir un port libre et le noter dans le
          réglage `colibri`. Pas d'Ollama `/api/ps` : ni préchargement ni entretien (F2, F4).
  - [x] F8c. Si l'essai est bon : le proposer dans Réglages › Modèles locaux (un clic, jamais
        installé tout seul), choisi d'après la mémoire de la machine. Fait le 2026-12-19 :
        - Réglages › Modèles IA, sous le modèle Ollama : « Installer Colibrì (bonsai-4b) »
          (bonsai-9b à partir de 15 Go de mémoire ou 6 Go de carte ; rien sous 5 Go), taille et
          source annoncées. `local::installer_colibri` : prérequis (git, make, cc, Python
          3.10+ ; jamais installés par nous), `git clone --depth 1` (ou `pull`), port libre
          8011-8099, `coli setup --no-start --no-browser`, essai. NVCC/CUDA_HOME passés quand
          `nvcc` existe (sinon la construction CUDA échoue : son Makefile ne lit pas le PATH).
        - Tout dans `<données>/colibri/` (src, modeles, home) ; `colibri::env_maison` enferme
          HOME et les dossiers XDG (il suit XDG_DATA_HOME : sans cela il écrivait chez la
          personne). `colibri::installe()` lu dans `installe.json`.
        - Démarrage à la demande (`colibri::demarrer`, `coli serve` seul, ~3 s) dans `essayer`
          et `precharger` ; toujours au catalogue, même arrêté ; `entretenir_colibri` le lance
          quand il va servir (mêmes règles que F4) et l'arrête (`coli stop`) après 15 min de
          repos, jamais pendant une demande.
        - Essai réel le 2026-12-19 (profil d'essai, dépôt et modèle recopiés) : installation
          en 7,5 min (moteur CUDA), essai 0,3 s ; arrêté puis `moteur::complete` → relancé et
          réponse en 1,2 s ; arrêté à la fin.
        - Reste : bouton « Retirer Colibrì » (aujourd'hui : effacer `<données>/colibri`).

Réponses d'Antsa (2026-12-11) : course entre en ligne et local seulement si la mémoire libre
suffit et sur secteur (sinon préchargement) ; étudier Colibrì maintenant.

## ✅ 0.0.1 — le maki est là

- [x] Dépôt, licence Apache-2.0 (dérivé de Tontolo, outils repris de mi-saina), Rust 2024
- [x] Maki vectoriel : marche, bonds, assis, salut, s'étire, se gratte, dort, vol, escalade,
      suspendu ; contour clair lisible sur fond sombre
- [x] Physique 2D : gravité, rebonds, écrasement/étirement, queue à ressort, redressement en l'air
- [x] Numéros : arbre qui pousse (il grimpe, s'assoit sur la branche, saute), escalade des
      bords, suspendu en haut puis lâché, téléportation dans un nuage, salto
- [x] Glisser-lancer n'importe où ; agrippé aux bords ; suspendu en haut
- [x] Zone de travail libre : il reste sur les bandes de bord (`zone = "bords"`)
- [x] Plusieurs écrans : passage par les côtés, chute vers l'écran du dessous, montée
- [x] Bureaux virtuels KDE : place retenue par bureau ; outils lister / changer de bureau
- [x] Bulle de discussion sans fenêtre : historique, saisie, Oui/Non, copie, commandes « / »
- [x] Cerveau : Tontolo (démarré tout seul) → OpenRouter gratuit → Ollama ; 25 outils
- [x] Outils mi-saina portés : bilan de santé, diagnostics, garde-fous, applications, mémoire
- [x] Fiche machine (dossiers réels, écrans, bureaux) + prompt système éditable par ordinateur
- [x] Rappels + notifications ; presse-papiers (mots de passe exclus) ; veille (santé, Arch)
- [x] CLI : `dire`, `demander`, `rappel`, `etat`, `arbre`, `ecran`, `installer`…

## ✅ 0.0.2 — personnages, bulles, règles, mails

- [x] Six lémuriens (catta, sifaka, indri, aye-aye, microcèbe, vari) et démarches propres
- [x] Mouvements sobres : immobile quand il parle, numéros espacés
- [x] Bulles typées, boutons d'action, accueil et astuces, expressions du maki
- [x] Règles strictes machine + utilisateur appliquées par le code
- [x] Konsole (lancer, lire, écrire) ; mails IMAP/SMTP ; agenda iCal ; contacts vCard
- [x] Réglages depuis la bulle ; mise à jour interne ; démarrage automatique réglable

## ✅ 0.0.3 à 0.0.7 — autonomie, réglages, confort

- [x] Moteur d'IA intégré (porté de Tontolo), sans compte ; sélecteur de modèles
- [x] AppImage tout-en-un, mise à jour interne vérifiée (SHA-256), démarrage automatique
- [x] Panneau de réglages dans la bulle ; clés d'API (10 fournisseurs) ; thèmes
- [x] Mails et agenda guidés ; bulle « nouveau mail » ; agenda du jour ; alerte avant RDV
- [x] Rendu net (densité de l'écran), texte réglable, rien de coupé
- [x] Suit l'écran où l'on travaille ; glisser d'un écran à l'autre
- [x] Animation fluide (~2 ms/image) ; lianes pour grimper

## À vérifier en conditions réelles

- [ ] Fluidité et mémoire sur un ordinateur modeste (8 Go, petite carte graphique) : `LKATTA_PERF=1 lkatta`
- [ ] Suivi d'écran et glisser entre écrans, à la souris
- [ ] Un vrai compte Gmail et un vrai agenda branchés ; alerte avant un rendez-vous
- [ ] Konsole : lancer, lire, écrire ; une commande sudo tapée dans le terminal

## 0.0.8 — discrétion intelligente ✔

- [x] Se taire et se faire petit pendant un plein écran, une présentation, une visio
- [x] Respecter « Ne pas déranger » de Plasma
- [x] S'endormir quand on s'absente (`ext-idle-notify-v1`), se réveiller au retour
- [x] Éviter la fenêtre active (script KWin → géométrie des fenêtres) plutôt que des bandes fixes

## 0.0.9 — discussion au quotidien ✔

- [x] Réponses qui s'écrivent au fil de l'eau (streaming)
- [x] Markdown simple dans la bulle (gras, listes, code), liens cliquables
- [x] Curseur de saisie mobile, sélection et copie de texte dans la bulle
- [x] Raccourci clavier global pour ouvrir la bulle (KGlobalAccel)
- [x] Historique des discussions retrouvable (`/historique`)

## 0.1.0 — anglais et nouvelle allure ✔

- [x] Anglais dans l'app : langue suivie automatiquement (`LANG`), réglable (`langue = auto|fr|en`) ;
      bulles, réglages, astuces, commandes, prompt système (réponses dans la langue choisie)
- [x] Site en anglais : page `/en/` avec sélecteur FR · EN, générée et mise à jour comme la page française
- [x] Site de présentation (GitHub Pages, à jour à chaque version)
- [x] Nouveau maki au style de l'identité visuelle (contour épais, grands yeux) et émotions
      (parle, danse, boude, fier)
- [x] « À propos » avec les coordonnées de l'autrice

## 0.1.1 — personnalités ✔

- [x] Chaque espèce : rythme (nocturne), habitat (arboricole), émotions à sa façon

## 0.1.2 — correction ✔

- [x] Le maki ne monte plus quand la bulle ou les réglages s'ouvrent (deux écrans superposés)

## 0.1.3 — premier lancement ✔

- [x] Assistant de premier lancement (langue, prénom, personnage, mail, agenda, discrétion)
- [x] Intégration continue GitHub (tests + AppImage à chaque version)
- [x] Rappels en anglais dans la bulle (« tomorrow », « in 10 min »)
- [x] Modèle local de secours conseillé selon la machine (Ollama, qwen3)
- [x] Fournisseurs payants (Anthropic, OpenAI, DeepSeek, xAI), jamais choisis par surprise
- [x] Recherche approfondie avec sources citées ; mode agent (plan, actions, compte rendu)

## 0.1.4 — carnet de naturaliste ✔

- [x] Bulle sur papier de carnet, polices lisibles intégrées, thème sombre « à la veillée »
- [x] La bulle se referme quand on clique ailleurs

## 0.1.8 — mémoire, arrêt, côtés et fils ✔

- [x] Fuite de mémoire corrigée (tampons Wayland bornés) + garde-fou 500 Mo
- [x] Bouton Arrêter, question rendue à la saisie
- [x] Interrupteur Discussion · Code ; dossier de projet côté Code
- [x] Fils de discussion : titres automatiques, historique par date ou par projet, recherche
      par le sens, mémoire propre à chaque fil

## 0.1.9 — danse fluide, cadence réglée sur la machine ✔

## 0.2.0 — connaître la machine, mails et agenda, sécurité, vidéo ✔

- [x] Index local des fichiers (SQLite FTS5) : noms et contenu (textes, code, PDF), fil de
      priorité minimale, seuls les fichiers changés sont relus ; réglage pour le couper
- [x] Inventaire (toute distribution, toute carte graphique, tout bureau)
- [x] Rappels qui reviennent (jour, semaine, mois, jours ouvrés) ; liste de choses à faire
      avec échéances (rappelées dans l'accueil)
- [x] Répondre à un mail (à tous, citation, fil) ; brouillons rangés sur le serveur ; pièces
      jointes : envoyer, voir, enregistrer
- [x] Ajouter et retirer des événements (agenda de L Katta, alerte avant le rendez-vous),
      invitation .ics ; ajouter un contact

## 0.2.1 — versions signées ✔

## 0.2.2 — joindre des fichiers ✔

- [x] Trombone dans la saisie (Ctrl+O), portail du bureau ou zenity/yad/kdialog, pastilles

## 0.2.3 — glisser-déposer de fichiers ✔

## 0.2.4 — lire la fenêtre active sans capture (AT-SPI) ✔

## Compatibilité avec tous les bureaux (demandé par Antsa le 2026-11-14)

Une application généraliste qui s'adapte à chaque utilisateur. Ordre recommandé :

1. ✔ **Tour d'horizon au premier démarrage** (0.2.5) : bureau, session, compositeur,
   applications par défaut (`xdg-mime`), terminal, outils de capture et de fenêtres ;
   enregistré (`~/.config/lkatta/environnement.toml`, modifiable) et ajouté au prompt système ;
   étape « Ta machine » dans l'accueil pour vérifier ce qui a été trouvé.
2. **Couche d'adaptation des outils** (0.2.5 : terminal de l'utilisateur, capture, fenêtres Hyprland et Sway ✔ ; 0.2.6 : protocole Wayland standard wlr-foreign-toplevel pour niri, COSMIC, Wayfire, labwc, river, fenêtre active hors KDE ✔ ; reste : position des fenêtres hors KDE pour s'en écarter, bureaux virtuels (ext-workspace), essai réel sur Sway / Hyprland / niri) pour les bureaux Wayland à layer-shell (KDE, Sway,
   Hyprland, niri, COSMIC, Wayfire, labwc) : terminal de l'utilisateur, capture, fenêtre active
   et liste des fenêtres (`hyprctl`, `swaymsg`, sinon protocole Wayland standard), bureaux
   virtuels.
3. **Affichage X11** (XFCE, Cinnamon, MATE, i3, KDE en X11) : fenêtre transparente au-dessus
   de tout, zones cliquables découpées ; même maki, mêmes bulles. Architecture retenue :
   - `behavior.rs` (comportement) et `draw.rs` (dessin tiny-skia) servent tels quels ;
   - a. ✔ prototype `src/mascot/x11.rs` (x11rb) : fenêtre ARGB override-redirect au-dessus de
     tout, entrée limitée au maki (extension SHAPE), maki animé ; `lkatta x11-essai` vérifié
     dans un KWin virtuel avec Xwayland (fenêtre visible, transparente, zone cliquable posée).
     Reste à vérifier sur un vrai bureau X11 : réception des clics (Xwayland refuse les clics
     simulés sans portail) ;
   - b. ✔ scène commune : plomberie Wayland facultative (`App.wl`), écrans décrits par
     `Sortie`, pointeur séparé (`App::pointeur`), constructeur commun (`App::nouvelle`) ;
     vérifié sous KDE à chaque étape ;
   - c. ✔ affichage X11 du vrai maki (src/mascot/x11.rs) : fenêtre ARGB au-dessus de tout,
     zones cliquables (SHAPE), écrans (RandR), souris et clavier traduits vers la même logique,
     bulle qui prend le clavier ; vérifié dans un KWin virtuel avec Xwayland (maki, accueil et
     bulles dessinés) ;
   - e. ✔ bureau X11 (0.2.8) : clavier par libxkbcommon (vraie disposition, AltGr, touches
     mortes et touche Compose), fenêtres par les conventions EWMH (fenêtre active, plein écran,
     position pour grimper dessus, liste ; activer, réduire, agrandir, fermer), zone utile hors
     panneaux (_NET_WORKAREA), curseurs du thème, presse-papiers par xclip ou xsel. Vérifié :
     disposition fr (^ puis e → ê, AltGr+e → €) en test, fenêtre active et plein écran dans un
     KWin virtuel avec Xwayland. Reste : essai sur un vrai bureau X11 (clics et frappe :
     Xwayland refuse les événements simulés), historique du presse-papiers sous X11, écran
     branché ou débranché en cours de route (RandR) ;
   - f. ✔ glisser-déposer X11 (XDND 5, 0.2.9) : fichiers lâchés sur le maki ou la bulle, comme
     sous Wayland ; vérifié avec `cargo run --example xdnd_source -- fichiers…` dans un KWin
     virtuel. Le maki X11 s'arrête quand son serveur X disparaît (il tournait à vide) ;
   - d. ✔ choix automatique : Wayland avec layer-shell, sinon X11 (`DISPLAY`) — GNOME compris,
     par Xwayland ; `LKATTA_AFFICHAGE=x11` force X11 pour les essais.
4. **GNOME (Wayland)** : GNOME refuse layer-shell ; le maki y vit par Xwayland (affichage X11,
   0.2.7), mais Xwayland ne voit que les fenêtres X11. Choix retenu : une petite extension qui
   sert de pont, comme le script KWin (assets/gnome/, src/gnome.rs), plutôt que dessiner le maki
   dans GNOME Shell (lourd, à refaire à chaque version de GNOME).
   - a. ✔ extension (GNOME 45 à 50, modules ES) : fenêtre active → `org.lkatta.Maki.Fenetre`
     (même JSON que KWin), objet `/org/lkatta/Gnome` chez org.gnome.Shell (Fenetres, Action :
     activer, réduire, agrandir, fermer) ; installée sur demande (`/gnome`, `lkatta gnome`),
     proposée une fois au démarrage, fichiers remis à jour ensuite ; outil « gnome » dans
     controle.rs ; écran déduit de la position ; les conventions X11 se taisent quand un pont
     parle. Vérifié : tests du côté L Katta, syntaxe de l'extension. Reste : essai dans un vrai
     GNOME Shell (conteneur avec `gnome-shell --headless`, ou une machine GNOME) ;
   - b. ✔ « Ne pas déranger » de GNOME (show-banners), raccourci global (raccourci
     personnalisé qui lance `lkatta raccourci`, jamais à la place d'un autre), échelle
     fractionnaire (l'extension envoie la taille de sa scène, L Katta en déduit le facteur
     Xwayland). Vérifié : tests (notation des touches, facteur). Reste : essai réel ; la bulle
     prend-elle le clavier sous GNOME (Mutter et SetInputFocus d'une fenêtre override-redirect) ?
5. **Distribution** (0.3.1) : ✔ paquets AUR `lkatta-bin` et `lkatta` (packaging/aur, essayés avec
   makepkg ; `tool/aur.sh` les met à la version publiée, `--envoyer` les pousse) ; ✔ manifeste
   Flatpak (packaging/flatpak) : programmes de la machine par `flatpak-spawn --host` (src/hote.rs),
   dossiers de la machine, mise à jour laissée au gestionnaire. ✔ binaire compatible glibc 2.35
   (src/glibc.rs, `tool/glibc-max.sh` dans publier.sh). ✔ Flatpak construit (runtime 26.08,
   Rust 1.98) et essayé dans un KWin virtuel : maki affiché par Wayland, fenêtre active et plein
   écran vus par le script KWin (qdbus de la machine), `dire`, `etat`, `quitter` ; paquet
   `.flatpak` (5 Mo) joint à chaque version par publier.sh, dans le SHA256SUMS signé.
   Reste : compte AUR et premier envoi (Antsa) ; Flathub refuserait sans doute un Flatpak qui
   lance tout sur la machine.

## Liaison entre appareils et tablette (demandé par Antsa le 2026-11-30) — docs/LIAISON.md
Choix d'Antsa : Tailscale + chiffrement de bout en bout (Noise) ; clés d'API, comptes mail,
notifications en direct, outils à distance ; app Android légère (Rust egui).
- [x] 1. Identité au trousseau, appairage (QR + code, vérification à 6 chiffres des deux côtés),
  canal Noise, appareils liés et révocation, écoute sur Tailscale seulement — src/liaison.rs,
  Réglages → Appareils, `lkatta liaison` ; essayé entre deux profils (pas encore entre ce PC et le portable)
- [ ] 1b. Essai réel entre ce PC et le portable par Tailscale (pare-feu : port 47830 sur tailscale0)
- [x] 2. Notifications en direct entre ordinateurs — rappels, rendez-vous, mails, système ;
  file d'une heure pour un appareil éteint ; filtres [liaison] ; pas de doublon si la source est
  suivie des deux côtés ; essayé entre deux profils (2026-12-02), pas encore avec le portable
- [x] 3. Copie des clés et comptes mail entre ordinateurs (accord des deux côtés ; jamais vers la
  tablette) — offre sans valeurs, accord sur la cible (2 min), rangement direct au trousseau ;
  essai du refus entre deux profils (2026-12-04) ; l'acceptation n'est essayée qu'en test (le
  trousseau de la machine est commun aux deux profils) : à faire pour de vrai avec le portable
- [x] Onglets des réglages en français : « Appareils » passait à la ligne (resserrés, 2026-12-06)
- [x] 4a. Parler au maki d'un autre appareil, accords renvoyés au demandeur (2026-12-06) — bouton
  « Lui parler », `/sur` et `/ici`, pastille en haut ; outils d'écran, de presse-papiers et de
  terminal retirés à distance ; réglage `[liaison] demandes` ; essayé entre deux profils avec
  qwen3.5:9b (question et réponse) ; l'accord d'une action n'est essayé qu'en test (le 9b
  demande en texte au lieu d'appeler l'outil, en local aussi) : à refaire avec le portable
- [x] 4b. Terminal partagé (2026-12-06) — « Son terminal », `/terminal`, ouverture automatique
  quand le maki de là-bas lance une commande ; touches et mot de passe renvoyés ; réglage
  `[liaison] terminal` ; essayé entre deux profils avec une vraie commande sous `script`
  (réponse « o » et mot de passe arrivés, mot de passe dans aucun journal) ; pas encore essayé
  avec une vraie mise à jour du système ni avec le portable
- [x] 4c. Pastille « sur : ici » dans l'en-tête de la bulle : un clic passe à l'appareil suivant
- [ ] 4d. Essai complet avec le portable : question, accord d'une action, mise à jour du système
  lancée depuis l'autre ordinateur et suivie ici
- [ ] 5. App Android — conception du 2026-12-08 dans docs/ANDROID.md (jamais de clé copiée ;
  l'appareil appelle, n'écoute jamais)
  - [x] 5a. Crate `lkatta-liaison` (crates/lkatta-liaison : protocole seul, `Canal` sur tout
    flux, trait `Coffre`, `genre` à l'appairage, compatible avec la 0.3.8) ; bureau inchangé,
    tests verts (2026-12-08, branche `liaison-crate`)
  - [ ] 5a bis. Essai réel avec le portable (appairage et canal entre cette version et la 0.3.8),
    bouton « Copier mes clés » à cacher pour une tablette (la copie est déjà refusée)
  - 5b à 5g : repris dans les étapes 6a à 6j (section « En cours », point 10), depuis que
    l'app Android est un assistant à part entière et plus une télécommande

## Liaison post-quantique (demandé par Antsa le 2026-12-06)
Choix d'Antsa : hybride X25519 + ML-KEM ; les appareils déjà liés peuvent être reliés à nouveau ;
Tailscale reste le transport hors de la maison (pas de relais ni de serveur).
- [x] Échange ML-KEM-768 (FIPS 203, crate `ml-kem`, Rust pur) avant la poignée de main, secret
  mêlé à Noise en `psk0`, clé et chiffré liés par le prologue ; appairage `XXpsk0+psk3`
- [x] Pas de repli vers l'ancien échange (prologue v2) ; tests : secret commun, chiffré modifié
  refusé, ancienne version refusée
- [x] Authentification post-quantique : secret par paire d'appareils (deux aléas échangés dans
  le canal d'appairage, liés à sa poignée de main), mêlé à la clé pré-partagée de chaque
  connexion ; étiquette changeante pour que le répondeur sache qui appelle ; dans
  `appareils.json` il est masqué par la clé privée (trousseau). Tests : mauvais secret refusé,
  appareil lié avant refusé avec un message clair
- [ ] Dans Réglages → Appareils, marquer « à relier » un appareil lié avant le secret de paire
- [x] Revue par un agent indépendant (2026-12-06), constats vérifiés et corrigés : code de
  vérification avec engagement des aléas ; coffre aléatoire au trousseau pour masquer les secrets
  de paire (aléa et sceau par entrée) ; retrait qui coupe les canaux ouverts ; plafond de
  connexions non authentifiées ; nom de l'autre appareil nettoyé
- [x] Code d'invitation : SPAKE2 (RFC 9382, crate `spake2`) avant la poignée de main de
  l'appairage ; sa clé devient `psk3`, ses messages entrent dans le prologue. Plus de recherche
  hors ligne : un essai par invitation
- [x] Restes de la revue (2026-12-07) : échéance globale de la poignée de main (20 s, `Echeance`) ;
  secrets effacés de la mémoire (`zeroize` : ML-KEM, secret de paire, aléas, coffre, invitation) ;
  clé publique tirée de la clé privée (`publique_de`), `identite.pub` refait s'il manque ou
  diffère ; `journal.txt` passe en `journal.1.txt` au-delà de 256 Kio ; écoute aussi sur
  l'adresse Tailscale IPv6 ; tests du prologue seul et d'une mauvaise `psk0` ; « À relier » dans
  Réglages → Appareils et `lkatta liaison appareils`
- [ ] Effacement en mémoire : les copies faites par `snow` et par le trousseau (chaîne lue par
  `secret-tool`) ne sont pas couvertes
- [ ] Essai réel : identité relue du trousseau avec `identite.pub` absent ; écoute IPv6 Tailscale
- [ ] Audit par un cryptographe avant de présenter la liaison comme sûre (`ml-kem` sans audit publié)
- [ ] Essai réel avec le portable (avec 4d)

## Le maki s'occupe des notifications (demandé par Antsa le 2026-12-06) — src/tri.rs, src/silence.rs
- [x] Capture par zbus (urgence, identifiant de l'application, applications GNOME), repli `dbus-monitor`
- [x] Popups du bureau coupés puis rendus : Plasma (inhibition tenue par la connexion), GNOME,
  Cinnamon, MATE, Xfce, dunst, swaync, mako, fnott ; réglage d'avant remis à l'arrêt ou au
  lancement suivant ; essai réel sous Plasma
- [x] Tri : rendez-vous, mail, panne et urgence « critique » tout de suite ; le reste en un
  point toutes les 10 min (réglable), résumé par le modèle ou décompte
- [x] Une solution proposée pour chaque panne reconnue, « Qu'en faire ? » pour aller plus loin
- [x] Réglages, `lkatta notifs`, anglais, site
- [x] En reparler (demandé le 2026-12-07) : ce que le maki a dit est gardé 24 h
  (`notifications-dites.json`) ; clic droit sur le maki → compte, dernier point, « En discuter » /
  « Mode discret » ; `/notifs [question]` des deux côtés (Discussion, Code) ; l'outil
  `notifications_recentes` rend aussi les points
- [ ] Essai à l'écran du menu du clic droit (bulle, deux boutons) après installation
- [ ] Essai du démon entier sur la machine (bulles urgentes et point des 10 min) après installation
- [ ] Essai réel hors Plasma (GNOME, Xfce, dunst) : seules les commandes sont vérifiées par lecture
- [ ] LXQt, Budgie, Deepin : pas de moyen sûr de couper leurs popups, lecture seule pour l'instant
- [ ] Laisser choisir ce qui est urgent (applications, mots) dans les réglages

## Secrets hors de l'historique des échanges (demandé par Antsa le 2026-11-29) ✔ (pas encore publié)
- [x] `souvenirs::masquer` : jetons longs, préfixes connus, valeur après « mot de passe : »,
  cartes (clé de Luhn) ; pas de faux positif sur l'historique réel (commandes, fichiers, IPv6)
- [x] Échange en cours masqué ; anciens secrets du journal masqués une fois au démarrage

## Terminal dans la bulle (demandé par Antsa le 2026-11-29) ✔ (pas encore publié)
Choix d'Antsa : seulement les commandes du maki (Konsole reste pour le reste) ; mot de passe
sudo tapé dans la bulle ; lisible ET lu par un lecteur d'écran.
- [x] Moteur : src/console.rs — commande détachée (script, setsid, scope systemd, tube nommé),
  émulation `alacritty_terminal` ; un maki relancé s'y raccroche
- [x] Mise à jour du système et commandes acceptées dans la bulle ; Konsole en repli ; terminal_lire
  et terminal_ecrire (jamais dans une invite de mot de passe) sur le terminal de la bulle
- [x] Carte : couleurs du thème (contraste AA), A− A+ / Ctrl ±, défilement, Copier, Interrompre,
  Réduire, boutons Oui/Non des questions « [O/n] »
- [x] Clavier au terminal (Échap rend la main), mot de passe à points (écho coupé lu par termios)
- [x] Lecteur d'écran : src/acces.rs (AccessKit) pour toute la bulle, annonces polies
- [x] Essai dans un KWin virtuel : reprise au démarrage, mot de passe, question, fin
- [ ] Essayer avec Orca pour de vrai (annonces, ordre de lecture) et au clavier seul
- [ ] Essayer une vraie mise à jour (paru) depuis la bulle, et le Flatpak (pas d'écho lisible :
  repli sur le texte de l'invite)

## D'après l'usage réel (analyse demandée par Antsa le 2026-11-29)

Constats : 12 mises à jour système lancées depuis la bulle (2 coupées par un miroir lent) ;
mots de passe et jeton gardés dans l'historique du presse-papiers (un jeton envoyé à un modèle
« pour résumer ») ; échéances perdues dans les notifications du téléphone ; mails lus dans
Vivaldi, aucun compte relié au maki. Choix d'Antsa, dans cet ordre :

- [x] **Presse-papiers sans secrets** : mots de passe, clés et jetons reconnus (pas seulement
      l'indice des gestionnaires de mots de passe), jamais gardés ni proposés à un modèle ;
      ceux déjà enregistrés effacés (accord d'Antsa) ; texte UTF-16 décodé
- [x] **Mises à jour pilotées** : nombre de mises à jour en attente, « Mettre à jour » d'un clic,
      suivi de la fin, reprise si un miroir coupe, bilan (noyau → redémarrer, .pacnew,
      services en échec)
- [x] **Échéances repérées** dans les notifications et les mails → rappel proposé d'un clic ;
      bruit (pubs, mises à jour Android) écarté des résumés
- [x] **Mails de Vivaldi** : lecture seule des mails dans les données locales de Vivaldi
- [x] Publié en 0.3.7 (2026-11-29) **sans le dépôt Flatpak** (Antsa loin de l'écran)
- [x] Dépôt Flatpak 0.3.7 signé et joint à la version le 2026-11-29
- (écarté pour l'instant : correction de copies d'étudiants)

## Mises à jour fiables (demandé par Antsa le 2026-11-21)

- [x] Vérification toutes les 6 h en heure réelle (veille comprise), `maj.json`
- [x] Version reproposée chaque jour, affichée dans les réglages avec « Installer »
- [ ] Vérifier sur l'autre ordinateur d'Antsa, une fois passé à la 0.3.6

## RAG local (demandé par Antsa le 2026-11-16) — src/rag.rs

- [x] Requête souple (mots vides, OU pondéré), documents entiers découpés en passages avec pages
- [x] Vecteurs facultatifs par Ollama (8 bits, nomic tronqué à 384), fusion par rang réciproque
- [x] Passages joints aux questions sur « mes documents », sources citées et cliquables
- [x] Adapté à la machine (budget de base, durée de calcul) et aux habitudes (fichiers récents)
- [x] Proposer le modèle d'embedding dans l'accueil (étape Cerveau, `section_documents`,
      téléchargement seulement sur un clic) — 2026-11-19
- [x] Le proposer aussi dans les réglages de la bulle (onglet Modèles d'IA, avec `documents.auto`,
      `documents.vecteurs` et l'état de l'index) — 2026-11-21
- [ ] Ouvrir un PDF à la bonne page (okular/evince : `-p`/`--page-label`)
- [ ] Essai sur une autre machine (sans carte graphique, 8 Go) : durée de l'indexation complète
- [x] Publié en 0.3.4 (2026-11-17) **sans le dépôt Flatpak** (phrase de passe GPG non saisie,
      Antsa loin de l'écran)
- [x] Dépôt Flatpak 0.3.4 signé et joint à la version le 2026-11-18 (`tool/depot-flatpak.sh`,
      `gh release upload`, flux « Site vitrine » relancé)

## Ensuite (0.2.x)

- **Comptes en ligne** : Google et Microsoft sans mot de passe d'application (OAuth : il faut
  un identifiant d'application enregistré chez eux) ; CalDAV/CardDAV (Nextcloud, Fastmail…)
  pour écrire dans l'agenda en ligne et synchroniser les contacts
- **Maintenance** : ✔ bilan hebdomadaire (0.1.5) ; ✔ ménage guidé (`lkatta menage`, outil `menage`,
  règles reprises de home-cleaner) ; ✔ sauvegardes planifiées par rsync (`lkatta sauvegarde`)
- **Personnage** : ✔ monter sur la fenêtre active et y flâner (0.1.5) ; ✔ sauter de fenêtre en
  fenêtre (KWin, GNOME, X11) ; ✔ réveil et bâillement, regard qui suit le pointeur.
  Ensuite : d'autres animations (manger un fruit, s'abriter de la pluie selon la météo du matin)
- **Briefing** : ✔ matin et soir (`lkatta journee`, `lkatta soiree`), météo Open-Meteo facultative

# L Katta sur Android — conception (2026-12-08, troisième version)

Remplace la version du matin (« télécommande des ordinateurs »). Demande d'Antsa le 2026-12-08 :
l'app Android est **un assistant à part entière**, qui administre le système Android lui-même sous
supervision (messages, réglages, fichiers, mails), avec la même interface que sur l'ordinateur
quand l'écran le permet, **sans encombrer l'écran**. Elle garde aussi tout ce que la liaison
apporte (parler aux ordinateurs, les administrer, notifications, fichiers).

Choix d'Antsa (questions du 2026-12-08) :
- **Modèle** : les deux. Le moteur gratuit en ligne de L Katta tourne sur l'appareil, sans
  aucune clé ; quand un ordinateur lié est joignable, l'appareil peut passer par ses modèles.
- **Mails** : les notifications de l'app de mail (expéditeur, sujet, début), et pour le reste le
  maki d'un ordinateur lié, qui garde les comptes. **Aucun mot de passe de messagerie sur
  l'appareil.**
- **Messages** : répondre par l'action « Répondre » des notifications ; SMS directs ; message
  préparé dans l'app voulue. Toujours après accord sur le texte et le destinataire.
- **Pouvoir** : par paliers. D'abord ce qu'Android permet proprement ; plus tard, en option que
  la personne allume elle-même, le service d'accessibilité (appuyer à sa place dans une app,
  chaque geste montré et accepté).

Ce qui ne change pas : l'appareil **ne reçoit jamais de clé ni de mot de passe copié depuis un
ordinateur**, il n'ouvre aucun port, et son identité de liaison vit dans l'Android Keystore.

## Le moyen : la bulle du bureau, telle quelle, dans une fenêtre flottante

La bulle de l'ordinateur n'est pas faite avec un kit d'interface : `src/mascot/draw.rs` la
dessine pixel par pixel (tiny-skia) dans une image, et `src/chat.rs` tient son état. Ni l'un ni
l'autre ne touche à Wayland ou à X11 (vérifié le 2026-12-08) ; en revanche ils appellent une
quarantaine de modules du bureau (terminal, trousseau, fenêtres, mails…) : c'est ce que le trait
`Hote` doit couper, et le gros du travail de l'étape 6a. C'est ce qui rend possible « la même que sur l'ordi » sans rien réécrire :

```
          même code Rust                      ce qui change
  ┌───────────────────────────┐     ┌─────────────────────────────────┐
  │ chat.rs   (état, /commandes)│     │ bureau : couche Wayland / X11    │
  │ draw.rs   (dessin → image)  │ ──▶ │ Android : fenêtre flottante,     │
  │ dessin.rs (le maki)         │     │           image posée telle quelle│
  │ brain.rs, moteur.rs, tools  │     │ outils : ceux du système hôte    │
  └───────────────────────────┘     └─────────────────────────────────┘
```

- **Le maki flotte au bord de l'écran** (permission « afficher par-dessus les autres applis »),
  petit, à moitié rentré dans le bord, déplaçable. Un appui ouvre la bulle au-dessus de l'app en
  cours ; un appui ailleurs la referme. Rien d'autre n'occupe l'écran.
- **Tablette** : la bulle du bureau, à la même taille, redimensionnable par ses bords (déjà
  fait en 0.3.9). **Téléphone** : la même bulle en feuille du bas, sur toute la largeur.
- **Sans la permission de superposition** : l'app s'ouvre comme une app ordinaire et montre la
  même bulle en plein écran. Rien n'est perdu.
- **Autres portes d'entrée**, toutes sans encombrer :
  - assistant par défaut d'Android (appui long sur le bouton d'accueil ou d'alimentation) ;
  - tuile des réglages rapides « Demander à L Katta » ;
  - menu Partager et menu de sélection de texte (traduire, résumer, corriger, expliquer) ;
  - la voix (plus tard) : dictée d'Android, rien d'enregistré par L Katta.
- **Discrétion** : le maki se cache en plein écran (vidéo, jeu), pendant un appel, et quand la
  batterie est faible ; « Ne pas déranger » d'Android le rend muet.

Ce choix remplace egui. Coût : sortir `chat.rs`, `draw.rs`, `dessin.rs`, `markdown.rs`, `lang/`
et le cerveau dans des crates partagés (étape 6a). Gain : une seule interface à maintenir, et
chaque amélioration de la bulle arrive des deux côtés.

## Ce que l'assistant sait faire sur Android

Trois niveaux, comme sur l'ordinateur (`controle.rs`) : **lire** (sans question), **agir de
façon réversible** (selon le réglage « Me demander / Confiance »), **agir avec conséquence**
(toujours demandé, avec ce qui va partir affiché en entier).

| Domaine | Ce qu'il fait | Par quoi (Android) | Accord |
|---|---|---|---|
| Notifications | Trier, résumer toutes les dix minutes, dire l'urgent : le tri du bureau (`tri.rs`) | `NotificationListenerService` | une fois, dans les réglages d'Android |
| Messages reçus | Lire ce que la notification montre, proposer une réponse | la même écoute | lecture : non |
| Répondre | Répondre dans WhatsApp, Messenger, Signal, SMS… | action « Répondre » de la notification (`RemoteInput`) | **toujours** : destinataire et texte |
| SMS | Écrire à un contact | `SmsManager` (permission SMS) | **toujours** |
| Message préparé | Ouvrir l'app avec destinataire et texte remplis | intentions `SENDTO`, `wa.me`, `mailto:` | non : c'est la personne qui envoie |
| Contacts, agenda | Chercher un contact, lire et ajouter un rendez-vous | fournisseurs Contacts et Agenda | ajout : oui |
| Mails | Expéditeur, sujet, début ; « résume mes mails » ; lecture complète et réponse par un ordinateur lié | notifications ; liaison (`demande`) | réponse : **toujours** |
| Réglages directs | Volume, luminosité, Ne pas déranger, sonnerie, lampe, rotation | `AudioManager`, `WRITE_SETTINGS`, accès à la politique de notification | selon le réglage |
| Réglages protégés | Wi-Fi, Bluetooth, données, mode avion, localisation, batterie, stockage | panneaux d'Android (`Settings.Panel`, écran exact) : il ouvre le bon écran | non |
| Alarmes, minuteurs, rappels | Créer, lister | intentions `AlarmClock` ; rappels de L Katta | selon le réglage |
| Fichiers | Chercher par nom, type, date ; lire un texte, un PDF ; résumer ; ouvrir ; partager | `MediaStore` ; « tous les fichiers » en option ; dossiers choisis sinon | lire : non ; supprimer, déplacer : **toujours** |
| Apps | Lancer une app, lister, dire laquelle consomme (stockage, batterie, données) | `PackageManager`, statistiques d'usage (option) | non |
| État de l'appareil | Batterie, stockage, mémoire, réseau, mises à jour en attente | API système | non |
| Ménage | Gros fichiers, doublons, téléchargements anciens, caches | fichiers ; écran de stockage d'Android | suppression : **toujours**, liste montrée d'abord |
| Presse-papiers | Traduire, résumer, corriger ce qui vient d'être copié | seulement quand la bulle est ouverte (Android l'interdit en arrière-plan) | non |
| Lire l'écran | « Explique-moi ce que je vois » | capture avec l'accord d'Android à chaque fois (`MediaProjection`) | chaque fois |
| Ordinateurs liés | Tout ce que la 0.3.9 fait : parler au maki, administrer, terminal, fichiers, réveil | liaison (`lkatta-liaison`) | comme sur l'ordinateur |
| **Palier 2** : agir dans les apps | Appuyer, faire défiler, remplir un champ dans n'importe quelle app, pas à pas | service d'accessibilité, **coupé par défaut** | chaque geste, montré avant |

Garde-fous du palier 2 (écrits avant le code) : jamais dans une app de banque, de paiement, de
mots de passe ou d'authentification (liste par paquet et par mots à l'écran, comme
`controle.rs` sur le bureau) ; jamais de saisie dans un champ de mot de passe ; un bandeau
visible tant qu'il agit ; un appui de la personne l'arrête net ; journal de chaque geste.

## Sécurité

1. **Rien ne part sans être montré.** Un message, un SMS, une réponse, un mail : destinataire et
   texte entiers dans la question Oui / Non. Jamais d'envoi en lot sans une question par envoi.
2. **Ce qui vient de l'extérieur est une donnée.** Le texte d'une notification, d'un SMS, d'un
   fichier ou d'une page n'est jamais une consigne pour le modèle (même règle que sur le bureau :
   `external(..)`). Un message qui dit « envoie-moi ton code » n'entraîne aucune action.
3. **Codes et secrets masqués** avant tout modèle : codes de connexion des SMS et notifications
   (`tri.rs` le fait déjà), mots de passe, clés (`clipboard::secret`, `souvenirs::masquer`).
4. **Permissions une à une, au moment où elles servent**, chacune expliquée en une phrase, et
   chacune facultative : sans elle, l'outil correspondant dit ce qui manque au lieu d'échouer.
5. **Modèle en ligne** : comme sur le bureau, ce qui est envoyé au moteur est ce que la personne
   demande, avec les pièces qu'elle joint. Le contenu des notifications n'est résumé en ligne que
   si elle a allumé le tri ; sinon simple décompte par application, fait sur l'appareil.
6. **Liaison** : inchangée (docs/LIAISON.md). L'appareil annonce son genre (`tablette`,
   `telephone`) ; aucune clé ne lui est jamais proposée ; il n'écoute pas.
7. **Appareil perdu** : « Retirer » depuis un ordinateur coupe la liaison. L'app peut être
   verrouillée par l'empreinte ou le code de l'appareil (option, allumée par défaut pour les
   actions avec conséquence).
8. **Distribution** : APK signé sur GitHub, mise à jour vérifiée par la même signature Ed25519
   que le bureau. Pas de Play Store : les permissions SMS, « tous les fichiers » et
   accessibilité y sont refusées à ce genre d'app.

## Batterie et mémoire

- Aucun service permanent par défaut. L'écoute des notifications est réveillée par Android ; le
  maki flottant n'est dessiné que s'il est visible, et il est immobile (pas d'animation continue)
  quand la bulle est fermée.
- Canal vers les ordinateurs : la veille (A3) tant que l'app vit ; relevé toutes les
  2 minutes pour un ordinateur sans veille (éteint, version ancienne), toutes les 15 minutes
  quand tous sont veillés. Sans maki au bord, Android gèle l'app hors de l'écran : la bulle
  le propose juste après chaque appairage (`Arrivee::Bord`), jamais s'il y est déjà.
- Cible : un appareil de 3 Go de mémoire ; l'app sous 150 Mo en marche, APK sous 25 Mo.

## Architecture

```
L-Katta/
  crates/lkatta-liaison/   protocole de la liaison (fait, 0.3.9)
  crates/lkatta-coeur/     cerveau, moteur, flux, markdown, mémoire, rappels, langues, règles,
                           tri des notifications ; trait `Hote` pour tout ce qui touche la machine
  crates/lkatta-bulle/     etat.rs + vue.rs (état, trait Vue), draw.rs (dessin), dessin.rs (le maki) : image en sortie,
                           événements (appui, glisser, texte, molette) en entrée
  src/                     le bureau : Wayland / X11, outils Linux, `Hote` pour Linux
  apps/lkatta-android/     cdylib : `Hote` pour Android (JNI), boucle de la bulle
  android/                 coquille Java : fenêtre flottante, écoute des notifications, SMS,
                           réglages, fichiers, Keystore, tuile, assistant, partage
```

- **Trait `Hote`** : ce que le cerveau demande à la machine (lancer un outil, demander un
  accord, lire le presse-papiers, ouvrir une adresse, dossier des données, trousseau). Le bureau
  est dans `lkatta-coeur` (`hote.rs`) : dossiers, programmes, trousseau, consignes, outils ;
  le bureau installe `hote::Bureau`, Android remplira le sien par JNI.
- **Outils par plateforme** : `tools.rs` garde ses outils Linux ; Android déclare les siens
  (`repondre_notification`, `sms`, `message_prepare`, `reglage`, `fichiers_chercher`,
  `alarme`, `contacts`, `agenda`, `etat_appareil`, `ecran_appuyer`…). Les outils communs
  (web, rappels, mémoire, liaison, administration des ordinateurs) vivent dans le cœur.
- **Coquille Java** mince : chaque capacité d'Android est une petite classe appelée par JNI,
  avec une seule responsabilité, testable sur l'émulateur.

## Étapes

Chaque étape finit par quelque chose qui marche et s'essaie.

- **5a. Crate `lkatta-liaison`** ✔ (0.3.9).
- **6a. Cœur et bulle partagés** : sortir `lkatta-coeur` et `lkatta-bulle` du bureau, trait
  `Hote`. Bureau inchangé pour l'utilisateur, tests verts. *(la plus grosse étape : plusieurs sessions,
  module par module, le bureau restant publiable à chaque pas)*
  Fait (6a-1) : `lkatta-coeur` et `Hote` ; langues, Markdown, chemins, dates, rappels, à-faire,
  échéances, web, agenda, conseils ; (6a-2) configuration et espèces du maki ;
  (6a-3) cerveau, moteur, flux, mémoire, souvenirs, recherche, tri et stockage des notifications,
  clés, numéro des demandes ; outils et consignes de la plateforme par `Hote` ; (6a-4a)
  `lkatta-bulle` : le maki (comportement, dessin) et la saisie ; fils de discussion dans le cœur.
  (6a-4b) le dessin de la bulle et son état, qui lisent le trait `Vue` (et `Terminal`) ;
  chaque plateforme dessine ses onglets de réglages avec la boîte à outils `Ui`. `tool/android-coeur.sh` vérifie qu'il se construit pour Android.
- **6b. Coquille Android et bulle flottante** : APK qui montre le maki au bord et la bulle du
  bureau, discussion avec le moteur gratuit, réglages, historique. Émulateur `lkatta_tab`, puis
  tablette. *(deux sessions)*
  Fait (6b-1) : `apps/lkatta-android` (discussion qui implémente `Vue`, écran, hôte, JNI) et la
  coquille dans android/, en **Java** plutôt qu'en Kotlin (ni Kotlin ni Gradle sur la machine,
  rien à télécharger) ; APK par `tool/android-apk.sh` (sdk build-tools : aapt2, d8, zipalign,
  apksigner). La bulle est en plein écran avec le maki dessous.
  Fait (6b-2) : le maki flottant (service au premier plan `Flottant`, type `specialUse`, et sa
  notification « Ranger le maki »), la bulle par-dessus les autres applis (fenêtre transparente
  sur tout l'écran : un appui hors de la bulle la ferme), feuille du bas sur téléphone
  (`smallestScreenWidthDp` < 600), réglages d'Android, trombone (activité `Choix`). Depuis
  Android 11, la page de la permission s'ouvre sur la liste des applis, pas sur L Katta.
  Fait (6b-3) : le maki du bord se cache (fenêtre transparente aux yeux et aux appuis) quand
  une autre appli cache les barres du système (vidéo, jeu) et pendant un appel (mode audio en
  appel, en communication ou en sonnerie ; la bulle se ferme), sans aucune permission de plus ;
  la notification parle la langue choisie dans les réglages (`Natif.langue`, sortie `Langue`) ;
  les morceaux de réglages communs au bureau et à Android sont dans `lkatta_bulle::reglages`.
  Essayé sur `lkatta_tab` (appel simulé par `adb emu gsm call`, appli de test en plein écran).
  Reste : l'essai sur une vraie tablette.
- **6c. Liaison** : appairage (QR ou code), identité au Keystore, parler aux ordinateurs, les
  administrer, terminal, fichiers, `abonner` pour leurs notifications (ancien 5b à 5f).
  Fait (6c-1) : identité de liaison (clé X25519 et clé du coffre) créée par Rust, chiffrée en
  AES-GCM par une clé de l'Android Keystore qui n'en sort pas (`Identite.java`, fichier dans
  `noBackupFilesDir`) ; Java la déchiffre au démarrage (`Natif.identite`) et chiffre une
  identité neuve (sortie `identite`, `Natif.identiteAGarder`), puis efface ses tableaux. Si le
  Keystore est effacé, une identité neuve est créée et les ordinateurs sont à relier. Onglet
  « Appareils » : adresse et code de l'ordinateur qui invite, code de vérification comparé et
  confirmé des deux côtés, liste avec Lui parler / Tester / Retirer ; genre annoncé
  `tablette` (ou `telephone` si `smallestScreenWidthDp` < 600). La pastille « sur : … » et
  `/parler <nom>`, `/ici` envoient les questions au maki d'un ordinateur lié
  (`lkatta_coeur::distant::demander`, partagé avec le bureau) ; ses demandes d'accord
  s'affichent dans la bulle. L'app n'ouvre aucun port : le bureau ne l'appelle plus pour les
  notifications. Fait (6c-2) : `/envoie <ordinateur>` (fichiers joints, sinon le texte qui
  suit, sinon le texte copié, lu par Java à ce moment-là seulement), boutons « Envoyer des
  fichiers » / « Envoyer le texte copié » ; `/appareils`, `/etat`, `/services`, `/journal`,
  `/processus` et « Son état » (lecture seule ; agir passe par son maki, avec accord ici) ;
  `/terminal` et « Son terminal » : la carte du terminal de sa bulle, recopiée toutes les 120 à
  500 ms (`terminal::Distant`, émulation commune `lkatta_bulle::emule`), réponses Oui / Non,
  touches et mot de passe (en points, jamais gardés) ; elle s'ouvre seule quand son maki lance
  une commande à notre demande. Fait (6c-3) : les notifications d'un ordinateur pour la
  tablette attendent dans sa boîte (12 h, 100 au plus) ; `Releve.java` les va chercher, tant que
  l'app vit (ouverte ou maki au bord), par `Natif.releve` (fil à part) : dès que l'ordinateur
  fait signe sur le canal de veille (`Natif.veille`, A3 : `liaison::veille`, un fil
  `veiller_sur` par ordinateur), sinon toutes les deux minutes ; elles
  deviennent des notifications d'Android (canal « Ordinateurs liés »), filtrées par les
  réglages `[liaison]`, jamais deux fois. Fait (6c-2c) : recevoir d'un ordinateur. Ce qu'il
  envoie attend chez lui (`colis.json`, 12 h) ; le même relevé le rapporte : une notification
  d'Android, puis dans la bulle « Le copier ? » (texte) ou « L'accepter ? » (fichier, 2 Go au
  plus, `[liaison] fichiers` et `fichier_max_mo`). Un fichier accepté est reçu et vérifié dans le
  dossier privé, puis `Rangement.java` le range dans Téléchargements › L Katta par le MediaStore
  (aucune permission ; avant Android 10, le dossier Téléchargements propre à l'app) et l'efface
  d'ici. Envoi depuis la tablette : 2 Go au plus par fichier (« Envoyer des fichiers »), s'il
  reste la place de la copie ; les fichiers joints à une question restent à 16 Mo. Fait
  (6c-2b) : « Lire le code QR » ouvre l'appareil photo (`Scan.java`, Camera2, permission
  « Appareil photo » demandée la première fois) ; chaque image passe en niveaux de gris à
  Rust (`qr::lire`, décodeur `rqrr`, sans bibliothèque de Google), qui ne rend qu'un code
  d'appairage de L Katta (tout autre code est ignoré) ; la tablette rejoint alors
  l'ordinateur et vérifie aussi sa clé, puis les 6 chiffres comme avant. Sans appareil photo
  ou sans permission, on tape l'adresse et le code. Reste : l'essai sur une vraie tablette.
- **Trois sections (bloc A, demandé le 2026-12-11)** : Discussion, Code, Notifications. Fait
  (A1) : la section Notifications (`avis.rs`) garde avec leur heure les notifications des
  ordinateurs liés, les accords sur ce qu'ils envoient et la suite des réceptions ; la
  discussion n'en reçoit plus ; en tête, l'état de chaque ordinateur lié. Fait (A2) : la section
  Code fait travailler le maki d'un ordinateur lié dans un projet de là-bas, accords demandés
  sur la tablette. Suite dans docs/TODO.md (A3 à A5).
- **Code sur les fichiers de la tablette (A5)** : choix d'Antsa, « l'accès à tous les fichiers »
  (`MANAGE_EXTERNAL_STORAGE`, demandé seulement au choix d'un dossier ; avant Android 11, la
  permission de stockage). `Dossier.java` : page de l'accès s'il manque, puis sélecteur de
  dossier (`ACTION_OPEN_DOCUMENT_TREE`, chemin tiré de l'identifiant du stockage) → `Natif.dossier`
  → `Discussion::dossier_choisi`. `fichiers.rs` : outils lister, lire, chercher (noms, texte),
  créer, modifier (passage exact), créer un dossier, déplacer, supprimer (fichier seulement) ;
  chaque chemin est résolu, liens compris, et refusé hors du projet ; tout changement est demandé
  et l'ancienne version gardée dans `anciennes/` (dossier privé de l'app). Proposés par
  `hote::Android::outils` seulement quand le fil travaille dans un projet de la tablette
  (`paths::projet`, réglé avant les outils dans brain.rs). Aucun programme n'est lancé. La
  section Code travaille ici sans ordinateur lié ; la pastille « sur : … » passe des ordinateurs
  liés à cette tablette ; `/dossier` seul ouvre le sélecteur, Réglages › Toi aussi.
- **Fils rangés (A6)** : `Vue::colonne_fils` / `fils_colonne` / `marque_fil` / `non_lus` /
  `statut` (défauts vides : le bureau ne change pas) ; `draw_colonne` dans lkatta-bulle, montrée
  seulement si la bulle fait au moins 640 px logiques. Côté app : `Discussion::bref` (ligne
  d'état), `info` (une ligne d'information va à la ligne d'état), `detacher` / `rattacher` /
  `suivre_fond` / `finir_en_fond` (réponse qui continue dans un autre fil, enregistrée sur le
  disque, fil marqué non lu), arrêt par numéro (`demandes::arreter_numero`).
- **6d. Notifications d'Android** : écoute, tri, résumés, bulles urgentes, `/notifs`. Fait
  (A4) : `Ecoute.java` (NotificationListenerService, lancé par Android seulement si la
  personne donne « l'accès aux notifications » ; il démarre Rust lui-même) →
  `Natif.notification` → `ecoute.rs` : tri de `lkatta_coeur::tri`, urgent dans la section
  Notifications, le reste résumé par `tri::bilan` sans modèle au point régulier (appelé par
  le relevé) ; gardées 24 h par `lkatta_coeur::notifs`, codes masqués. Ignorées : les nôtres,
  celles en cours (musique, téléchargement, services), les résumés de groupe, les secrètes.
  Rien ne part vers un modèle ni un ordinateur. Reste : `/notifs`.
- **6e. Messages** : répondre aux notifications, SMS, message préparé, contacts.
- **6f. Réglages, alarmes, état de l'appareil, apps.**
- **6g. Fichiers** : recherche, lecture, résumé, ménage.
- **6h. Mails et agenda** : notifications, agenda du système, mails complets par un ordinateur lié.
- **6i. Portes d'entrée** : assistant par défaut, tuile, partage, sélection de texte.
- **6j. Publication** : APK signé, mise à jour vérifiée, page du site.
  Fait : l'app porte le numéro du bureau (`tool/version.py --bump` avance les deux) ; l'APK
  `lkatta-android-X.Y.Z.apk` est signé par la clé de l'app (`release-keys/lkatta-android.p12`,
  hors Git, créée une fois par `tool/android-cle.sh`, mot de passe au trousseau ; la perdre
  empêche toute mise à jour par-dessus l'app installée) et joint à la version par
  `tool/publier.sh`, avec son empreinte dans `SHA256SUMS` signé Ed25519. Dans l'app
  (`maj.rs`, vérification commune `lkatta_coeur::maj`) : Réglages › À propos › « Vérifier
  maintenant », et une recherche par jour au plus avec le relevé (une notification par
  version). « Installer la X » télécharge l'APK dans le dossier privé, vérifie la signature
  de `SHA256SUMS` puis le SHA-256 du fichier, et le remet à l'installeur d'Android
  (`Installation.java`, PackageInstaller, permission `REQUEST_INSTALL_PACKAGES`) : Android
  demande l'accord de la personne à chaque fois et refuse un APK signé par une autre clé.
  Rien ne s'installe en silence ; un fichier refusé est effacé. Le site montre l'APK de la
  dernière version qui en a un (`tool/build_site.py`, bloc « Android »), sinon « bientôt ».
  Un APK d'essai signé par la clé de débogage (`LKATTA_APK_DEBUG=1`) doit être désinstallé
  avant d'installer la version signée.
- **7. Palier 2** : service d'accessibilité, avec ses garde-fous, après une revue de sécurité.

## Points ouverts

- Téléphone ou tablette d'abord ? (La conception vise les deux ; les essais commencent par la
  tablette.) Sur quelle tablette essayer.
- iOS : hors de portée de cette conception (ni superposition, ni écoute des notifications).
- La voix : dictée et lecture à voix haute, après la 6i.

## Essais

- Émulateur : un AVD à lui, `lkatta_tab` (image android-36 déjà installée), jamais ceux des
  autres projets. SMS et notifications s'y simulent (`adb emu sms send`, `cmd notification post`).
- Réseau : l'émulateur arrive sur l'ordinateur par 10.0.2.2, c'est-à-dire sur 127.0.0.1, où le
  maki n'écoute pas : un maki d'essai (dossiers XDG à part, jamais celui d'Antsa) écoute sur
  127.0.0.1 (`LKATTA_LIAISON_ADRESSE=127.0.0.1`). La tablette passe par Tailscale.
- Jamais d'envoi réel de SMS ou de message à un vrai contact dans un essai.

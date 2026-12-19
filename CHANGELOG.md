# Journal des versions

Règle : chaque chiffre va de 0 à 9 (0.0.9 → 0.1.0, 0.9.9 → 1.0.0).

## Pas encore publié

- Colibrì peut s'installer en un clic depuis Réglages › Modèles IA, comme second moteur
  local facultatif : le petit modèle conseillé pour ta machine (bonsai-4b, 1,2 Go), le moteur
  construit sur place. Le maki le lance quand il sert (quelques secondes) et l'arrête après un
  long repos. Tout reste dans le dossier de L Katta.
- Un modèle servi par Colibrì est mesuré comme ceux d'Ollama (attente du premier mot,
  vitesse) : le choix du modèle local en tient compte. Essayé sur une vraie machine avec le
  petit modèle bonsai-4b : premier mot en moins d'une seconde, outils compris.
- Colibrì, s'il tourne sur ta machine, est reconnu comme moteur local (réglage `colibri` :
  « auto », une adresse, ou « non »). Seulement si sa réponse est bien la sienne : un autre
  programme sur le même port n'est jamais pris pour lui. Rien n'est installé.
- Jamais de repli silencieux : quand le modèle local répond à la place des modèles en ligne,
  ou un autre modèle à la place de celui que tu as choisi, ou un autre moteur, le fil le dit.
- Modèle local plus fiable : il est essayé juste après son installation (tu sais tout de
  suite s'il répond), un téléchargement coupé reprend là où il s'était arrêté (trois fois au
  plus), et un modèle local bloqué est abandonné d'après son temps de chargement mesuré.
- Le modèle local reçoit un contexte court pour répondre plus vite : les derniers échanges
  seulement (les questions plus anciennes rappelées en une ligne), les résultats d'outils
  raccourcis, et 12 outils au plus, choisis d'après la question.
- Le modèle local est choisi d'après ce qu'il coûte sur ta machine, mesuré à chaque réponse
  (attente du premier mot à froid et à chaud, vitesse, mémoire prise) et d'après la mémoire
  libre du moment : un modèle déjà chargé passe devant, un modèle qui ne tient pas ou trop
  lent ici est écarté.
- Le modèle local reste prêt quand il va servir : après une peine des modèles en ligne (moins
  de 30 minutes), ou aux heures où il a déjà répondu. Sinon il est rendu à la machine. Le maki
  ne rend jamais un modèle qu'il n'a pas chargé lui-même, ni n'en déloge un autre, et ne garde
  rien si la mémoire libre manque.
- Course entre en ligne et local : sur secteur, si le premier mot d'un modèle en ligne tarde
  (2,5 fois l'attente habituelle mesurée sur ta machine, entre 4 et 20 secondes), le modèle
  local part aussi ; le premier qui écrit répond, l'autre est arrêté. Sur batterie, le local
  est seulement préchargé. Jamais si Ollama sert un autre modèle ou si la mémoire manque.
- Quand les modèles en ligne peinent (un échec, ou un premier mot qui tarde plus de
  8 secondes), le modèle local est chargé à côté, pour être prêt si son tour vient. Jamais si
  Ollama sert déjà un autre modèle (il n'est pas délogé) ni si la mémoire libre manque.
- Sans réseau, le maki va droit au modèle de la machine (Ollama ou autre moteur local) au
  lieu d'attendre que les modèles en ligne échouent l'un après l'autre. Le réseau est regardé
  en moins de 2 secondes et l'état est gardé (une minute en ligne, 15 secondes hors ligne).
- App Android : la section Code peut travailler sur un dossier de la tablette elle-même. Tu
  choisis le dossier (`/dossier` seul, ou Réglages › Toi) ; Android demande d'abord « l'accès à
  tous les fichiers », dont le maki ne se sert que pour ce dossier. Il y lit, cherche, crée,
  modifie, déplace ou supprime des fichiers, chaque changement avec ton accord, et garde
  l'ancienne version ; tout chemin qui sort du dossier est refusé.
- App Android : la section Code fonctionne. Elle fait travailler le maki d'un ordinateur lié
  sur ses fichiers, dans le projet que tu choisis (bouton Historique ou `/dossier ~/chemin`) ;
  chaque changement qu'il veut faire t'est demandé sur la tablette. Chaque section garde ses
  propres fils.
- App Android : la section Notifications montre en tête l'état de chaque ordinateur lié
  (joignable ou non, processeur, mémoire, batterie), a son titre et un bouton « Tout effacer ».
- Bureau : le projet demandé par un appareil lié pour le côté Code est vérifié ici (il doit
  exister, jamais un dossier système).
- App Android : les notifications, textes et fichiers d'un ordinateur lié arrivent en
  quelques secondes au lieu de 2 minutes au plus. L'app garde une connexion ouverte avec
  chaque ordinateur tant qu'elle vit ; l'ordinateur lui fait signe dès que quelque chose
  l'attend. Un ordinateur éteint ou plus ancien est relevé toutes les 2 minutes, comme avant.
- App Android : les fils sont rangés. Sur tablette, la liste des fils de la section est à
  gauche : un appui pour passer de l'un à l'autre. Un point marque le fil où une réponse est
  arrivée, et la section qui en a (« Chat 1 »). Changer de fil n'arrête plus une réponse :
  elle continue et t'attend dans son fil. Les petites lignes (aide, accord donné, envoi en
  cours) passent dans une ligne au-dessus de la saisie, qui s'efface d'elle-même.
- App Android : le maki trie les notifications de la tablette, si tu lui donnes « l'accès aux
  notifications » (Réglages › Toi › Autoriser…). L'urgent (rendez-vous, mail, appel, alarme,
  panne) arrive tout de suite dans la section Notifications, le reste en un résumé toutes les
  10 minutes. Elles restent sur la tablette : aucun modèle d'IA ni aucun ordinateur ne les lit,
  et les codes de connexion sont masqués.
- App Android : juste après avoir lié un ordinateur, l'app propose de rester au bord de
  l'écran, par-dessus les autres applis. Sans cela, Android l'endort dès qu'elle n'est plus à
  l'écran et rien n'arrive avant qu'on la rouvre.

## 0.4.1 — 2026-12-11

- App Android : l'APK est signé par la clé de l'app et joint aux versions, au même numéro que
  le bureau ; le site le propose. L'app cherche sa mise à jour (Réglages › À propos, et une
  fois par jour), vérifie la signature de la version et l'empreinte du fichier, puis Android
  demande l'accord avant d'installer.
- App Android : le maki du bord se cache pendant une vidéo ou un jeu en
  plein écran et pendant un appel, puis revient ; sa notification suit la langue choisie dans
  les réglages.
- Les réglages communs au bureau et à Android (toi, cerveau, allure, à propos) sont écrits une
  seule fois ; rien ne change à l'écran du bureau.
- App Android : la tablette se lie à un ordinateur (adresse et code
  montrés par l'ordinateur, code de vérification des deux côtés) et pose ses questions à son
  maki, avec les demandes d'accord dans la bulle ; son identité est gardée par l'Android
  Keystore.
- Bureau : une tablette liée n'est plus appelée pour les notifications (elle n'écoute pas).
- App Android : depuis la tablette, envoyer des fichiers et du texte à un
  ordinateur lié (`/envoie`, boutons « Envoyer des fichiers » et « Envoyer le texte copié »,
  accord demandé là-bas) ; voir son état, ses services, son journal et ses processus
  (`/appareils`, `/etat`, `/services`, `/journal`, `/processus`, bouton « Son état ») ; suivre
  le terminal de sa bulle (`/terminal`, bouton « Son terminal »), y répondre Oui / Non et y
  taper un mot de passe, qui reste en points et n'est gardé nulle part.
- App Android : les notifications des ordinateurs liés (rappels, mails,
  système) arrivent en notifications d'Android ; la tablette va les chercher toutes les deux
  minutes tant que l'app vit (ordinateur : boîte de 12 h). `lkatta liaison ecouter <texte>`
  garde une notification d'essai pour les tablettes liées.
- Envoyer à une tablette liée : fichiers et texte copié sont gardés par l'ordinateur (12 h) et
  proposés sur la tablette à son prochain relevé ; elle demande « Le copier ? » ou
  « L'accepter ? », range les fichiers dans Téléchargements › L Katta sans les ouvrir.
  `lkatta liaison envoyer <appareil> --texte <texte>` envoie un texte.
- App Android : une section « Notifications » à côté de Discussion et
  Code. Ce qui arrive des ordinateurs liés (leurs notifications, les fichiers et les textes
  envoyés, tes accords) y est rangé avec l'heure, et ne charge plus la discussion.
- App Android : « Lire le code QR » lie la tablette à un ordinateur avec
  l'appareil photo, sans rien taper ; la clé de l'ordinateur est vérifiée en plus du code à
  6 chiffres. Le décodeur est en Rust, sans bibliothèque de Google.
- App Android : envoyer à un ordinateur des fichiers jusqu'à 2 Go (16 Mo
  auparavant).
- Un « Arrêter » dans la bulle ne coupe plus un fichier qu'une tablette est en train de prendre.
- Le code d'envoi, les vues de l'administration et l'émulation du terminal sont communs au
  bureau et à Android ; rien ne change à l'écran du bureau.

## 0.4.0 — 2026-12-09

- **Commandes accordées une fois pour toutes** : ce qui ne supprime ni ne remplace rien
  (`pdftotext` vers l'écran, `unzip` sans écraser ou dans un dossier neuf, `tar` qui n'écrase
  pas, `mkdir`, même après un `cd … &&` ou avec `2>&1 | head`) n'est demandé qu'une fois par
  programme ; ce qui ne fait que lire n'est plus demandé du tout, même enchaîné. Tout le reste
  reste demandé à chaque fois. `lkatta accords` montre les programmes accordés,
  `lkatta accords oublier` les retire.
- Préparation de l'app Android (étape 6a, première partie) : le cœur partagé `lkatta-coeur`
  (langues, Markdown, emplacements des données, dates, rappels, à-faire, échéances, recherche
  web, agenda, conseils, configuration, espèces du maki, puis le cerveau, le moteur intégré, la
  mémoire, les souvenirs, la recherche approfondie et le tri des notifications) et le trait
  `Hote`, par lequel chaque plateforme fournit ses dossiers, ses outils, ses consignes et son
  trousseau ; puis `lkatta-bulle` : le maki lui-même (comportement, dessin), la saisie de
  texte et le dessin de la bulle de discussion, qui lit l'état par le trait `Vue`. Rien ne
  change pour le maki de bureau : les aperçus sont identiques avant et après.
- Première app Android (étape 6b-1, pas encore publiée) : la bulle du bureau en plein écran,
  le maki en bas, la discussion avec le moteur gratuit, l'historique des fils et le choix du
  modèle ; construite par `tool/android-apk.sh`, essayée sur émulateur.
- App Android, étape 6b-2 (pas encore publiée) : le **maki flottant** au bord de l'écran,
  par-dessus les autres applis (permission « afficher par-dessus les autres applis », service
  au premier plan avec sa notification « Ranger le maki ») ; un appui ouvre la bulle à côté de
  lui (tablette) ou en feuille du bas (téléphone), un appui ailleurs la ferme, on le fait
  glisser d'un bord à l'autre. Réglages d'Android dans la bulle (prénom, langue, cerveau,
  thème, personnage, maki flottant, À propos), « Touche ici pour écrire », et le trombone :
  les fichiers choisis dans le sélecteur d'Android partent avec la question.
- Moteur intégré : la première question d'un profil neuf rafraîchit d'abord la liste des
  modèles gratuits. Sans le démon (`lkatta demander` seul), le moteur gardait la liste
  embarquée, dont les fournisseurs ont retiré la plupart des modèles : aucun ne répondait.

## 0.3.9 — 2026-12-08

- **Bulle à taille fixe** : la bulle de discussion garde la même taille dans toutes les sections
  (discussion, réglages, historique, modèles, terminal) ; le contenu défile dedans. Elle se
  redimensionne en tirant un bord, et garde la taille choisie (Réglages → Apparence → « Taille
  d'origine » pour revenir à 420 × 500). Le terminal prend toute la place de la bulle.
- Clic droit sur le maki : la bulle montre les trois derniers résumés et alertes de
  notifications, plus seulement le dernier.
- **Envoyer un fichier à un appareil lié** : joins des fichiers à la bulle (trombone ou glisser-déposer) puis `/envoie <appareil>` ; l'autre appareil demande l'accord avant de recevoir quoi que ce soit, vérifie le fichier et le range dans ses téléchargements, sous « L Katta », sans jamais l'ouvrir. Aussi : `lkatta liaison envoyer <appareil> <fichier>…`.
- **Texte copié à la demande** : `/envoie <appareil>` sans fichier joint envoie le texte copié (jamais un mot de passe, une clé ni un jeton) ; là-bas il va dans /presse et une bulle propose « Copier ». Jamais automatique.
- **Liaison** : le protocole (appairage, canal chiffré, appareils liés) passe dans un crate à part,
  `lkatta-liaison`, que l'app Android partagera ; rien ne change à l'usage ni sur le réseau. Chaque
  appareil annonce son genre à l'appairage (ordinateur, tablette, téléphone) : la copie des clés
  n'est jamais proposée à autre chose qu'un ordinateur. Un appareil en 0.3.8 se lie comme avant.
- **Administration de l'ordinateur** : état chiffré (`/etat`), services systemd et services web
  sondés (`/services`), dernières erreurs du journal (`/journal`), programmes gourmands
  (`/processus`). Le maki peut démarrer, arrêter ou relancer un service, verrouiller, mettre en
  veille, redémarrer, éteindre, et demander à un programme de s'arrêter : toujours après ton
  accord ; pour un service du système, tu tapes ton mot de passe toi-même dans le terminal de la
  bulle (rien n'est installé). Détails : docs/ADMIN.md.
- **Administration à distance** : la même chose sur un ordinateur lié. `/etat portable`, `/services
  portable`, `/journal portable`, `/processus portable`, ou en langage courant (« comment va le portable ? »,
  « relance tel service sur le portable », « éteins le portable »). Tu acceptes chaque action sur
  l'appareil où tu es ; l'ordinateur visé refait tous les contrôles, la note dans son journal et la
  montre à son écran. Les droits d'administrateur passent par son terminal, qui s'ouvre chez toi
  pour y taper le mot de passe. Réglages → Appareils : « Voir et agir », « Voir seulement » ou
  « Non ».
- **Tableau de bord** (`/appareils`) : tous tes ordinateurs d'un coup d'œil, état et services en
  panne. **Ronde du maki** : il te prévient si un ordinateur lié ne répond plus depuis longtemps,
  si un service y tombe, si son disque se remplit ou s'il chauffe. **Réveil par le réseau** :
  `/reveille portable` (même réseau local, Wake-on-LAN activé sur l'appareil).
- **Tableaux** : un tableau Markdown dans une réponse s'affiche en colonnes alignées (en-tête en
  gras, cellules repliées dans leur colonne) au lieu de lignes de « | » ; les filets « --- » ne
  s'affichent plus.
- **Moins de questions** : créer un fichier ou un dossier neuf dans tes dossiers (`creer_fichier`,
  `mkdir`, `touch`) ne demande plus ton accord, comme lire ou lister. Toujours demandé : remplacer
  ou supprimer, écrire dans un dossier caché (`.config`, `.local`…) ou hors de ton dossier
  personnel, et toute modification du système.

## 0.3.8 — 2026-12-07

- **Liaison résistante aux ordinateurs quantiques** : l'échange de clés entre appareils liés est
  maintenant hybride, X25519 et ML-KEM-768 (la norme FIPS 203 du NIST). Un échange enregistré
  aujourd'hui ne pourra pas être déchiffré plus tard, même par un ordinateur quantique : il
  faudrait casser les deux à la fois. Une clé ML-KEM neuve à chaque connexion, liée à la poignée
  de main Noise ; un appareil resté à une version sans cet échange est refusé, sans repli.
  L'identité aussi résiste : à l'appairage, les deux appareils créent un secret qui n'appartient
  qu'à eux, mêlé ensuite à chaque connexion. Imiter la clé d'un appareil ne suffit plus pour se
  faire passer pour lui. Les appareils liés avant cette version sont à retirer puis à relier.
  Après une revue de sécurité : le code de vérification ne peut plus être orienté par un
  intermédiaire, les secrets de paire sont masqués par une clé aléatoire du trousseau, et retirer
  un appareil coupe aussi ses connexions déjà ouvertes. Le code d'invitation passe par SPAKE2 :
  qui intercepte l'appairage ne peut plus chercher le code hors ligne, il n'a qu'un essai.
  Toute la poignée de main doit finir en 20 secondes (une connexion qui traîne exprès est
  fermée), les secrets sont effacés de la mémoire dès qu'ils ne servent plus, la clé publique
  vient toujours de la clé privée du trousseau, le journal des connexions ne grossit plus sans
  fin, et l'écoute se fait aussi sur l'adresse IPv6 de Tailscale. Un appareil lié avant cette
  version est marqué « À relier » dans Réglages → Appareils.

- **Le maki s'occupe des notifications de l'ordinateur** (Réglages → onglet du maki →
  « Notifications de l'ordinateur », coupé par défaut) : les popups du bureau sont coupés et c'est
  lui qui parle. Un rendez-vous, un mail ou une panne sont dits tout de suite ; pour une panne
  (disque plein ou fragile, batterie, mémoire, surchauffe, mise à jour échouée, périphérique,
  réseau, programme planté) il propose quoi faire, et « Qu'en faire ? » lui fait chercher la
  cause. Le reste est résumé d'un bloc toutes les dix minutes (durée réglable), par son modèle ou
  par un simple décompte ; publicités et rappels sans intérêt sont seulement comptés. Marche avec
  Plasma, GNOME, Cinnamon, MATE, Xfce, dunst, swaync, mako et fnott ; ailleurs il lit les
  notifications sans couper les popups. Rien n'est effacé : tout reste dans le centre de
  notifications du bureau, et les popups reviennent dès que L Katta s'arrête (`lkatta notifs
  rendre` au besoin). Les codes de connexion sont masqués avant tout résumé.
  Pour en reparler : clic droit sur le maki, puis « En discuter » ; ou `/notifs` dans la bulle,
  côté Discussion comme côté Code (`/notifs ta question` pour une question précise). Le maki
  garde 24 h ce qu'il a dit (alertes et points) et s'en sert pour répondre. Le mode discret est
  maintenant le second bouton du clic droit.
- Notifications : l'urgence annoncée par l'application est lue, et celles des applications GNOME
  (`org.gtk.Notifications`) sont captées aussi.

- Résumé des notifications : un seul paragraphe qui te tutoie, sans phrase d'introduction ni
  liste, même quand un petit modèle local ne suit pas la consigne (sa réponse est remise en forme).
- Pointeur de la souris : il reprend sa forme en entrant sur la bulle (il gardait celle de la
  fenêtre d'avant, souvent la barre de saisie), et devient une main sur tous les boutons.
- **Terminal dans la bulle** : les commandes du maki (mise à jour du système, commande acceptée)
  s'affichent et se pilotent dans la bulle, plus dans une fenêtre à part. Couleurs accordées au
  thème avec un contraste lisible, texte agrandissable (A− A+, Ctrl + / Ctrl −), boutons Oui/Non
  pour les questions comme « [O/n] », champ à points quand sudo demande le mot de passe (tapé
  dans la bulle, jamais gardé ni montré au modèle), Copier, Interrompre, Réduire. La commande vit
  à part du maki : un maki relancé ou mis à jour ne coupe jamais une mise à jour en cours, il s'y
  raccroche. Konsole reste utilisé quand la bulle n'est pas là.
- **Lecteur d'écran** : la bulle est décrite à Orca (AccessKit) : messages, saisie, boutons,
  terminal ; ce qui arrive (réponse, nouvelles lignes, question, mot de passe demandé) est annoncé
  sans submerger.
- **Appareils liés** (étape 1 de la liaison, docs/LIAISON.md) : Réglages → Appareils relie deux
  ordinateurs par un code QR ou un code à usage unique, puis un code de vérification à confirmer
  des deux côtés. Canal chiffré de bout en bout (Noise), par Tailscale s'il est là, sinon le réseau
  local ; jamais de serveur. Identité de l'appareil au trousseau ; « Tester » et « Retirer » pour
  chaque appareil. En ligne de commande : `lkatta liaison`.
- **Notifications en direct entre appareils liés** (étape 2) : rappels, rendez-vous, nouveaux
  mails (expéditeur et sujet), fin de mise à jour du système, santé de la machine et sauvegarde
  s'affichent aussi sur les autres appareils, par le canal chiffré, avec le nom de l'appareil
  d'origine. Un appareil éteint les retrouve à son retour pendant une heure ; un mail ou un
  rendez-vous qu'il suit déjà n'est pas montré deux fois. Réglages → Appareils → Notifications
  partagées : envoyer, recevoir, et quoi afficher. Une bulle reçue n'ouvre jamais de lien ni
  ne lance d'action. Essai : `lkatta liaison notifier`.
- **Copier ses clés d'API et comptes mail vers un autre ordinateur** (étape 3) : Réglages →
  Appareils → « Copier mes clés » sous l'appareil, on coche ce qu'on veut copier. L'autre
  ordinateur montre la liste (et ce qu'elle remplacerait) et attend ton accord deux minutes au
  plus ; seulement alors les valeurs passent, chiffrées, droit dans son trousseau : rien sur
  disque. Jamais vers une tablette ou un téléphone. Un appareil retiré rappelle ce qu'il avait
  reçu, pour le changer s'il est perdu. En ligne de commande : `lkatta liaison copier`.
- **Parler au maki d'un autre appareil** (étape 4, première partie) : Réglages → Appareils →
  « Lui parler », ou `/sur portable` dans la bulle. Une pastille « → portable × » en haut rappelle à qui
  vont les questions (un clic, ou `/ici`, revient au maki d'ici). Le maki de là-bas répond avec
  ses modèles, ses fichiers et ses outils ; chaque action qu'il veut y faire t'est demandée ici,
  en « Oui / Non ». Il n'a ni le clavier, ni les fenêtres, ni le presse-papiers, ni la capture
  d'écran, ni le terminal de là-bas, et une bulle y signale qui lui parle. Réglages → Appareils
  → « Le maki d'ici leur répond » pour couper. En ligne de commande :
  `lkatta liaison demander portable [--code] question`.
- **Terminal partagé entre appareils liés** (étape 4, suite) : Réglages → Appareils → « Son
  terminal », ou `/terminal portable`, affiche ici le terminal de la bulle de l'autre ordinateur, en
  direct ; on y répond (« [O/n] », Ctrl+C) et le mot de passe de sudo se tape ici, dans le champ à
  points : il passe chiffré, sans écho, n'est gardé nulle part. Quand le maki de là-bas lance une
  commande ou la mise à jour du système à ta demande, son terminal s'ouvre tout seul ici. L'écran
  de là-bas signale qui le suit ; Réglages → Appareils → « Partager le terminal de la bulle » pour
  couper. En ligne de commande : `lkatta liaison terminal portable`.
- **Choisir à qui parler d'un clic** : la pastille « sur : ici » en haut de la bulle passe à
  chaque appareil lié, puis revient ici.
- Les huit onglets des réglages tiennent sur une ligne (« Appareils » passait à la ligne en
  français).
- **Historique des échanges sans secrets** : jetons, clés, mots de passe donnés après « mot de
  passe : » et numéros de carte y sont masqués ; ceux déjà gardés le sont au démarrage.

## 0.3.7 — 2026-11-29

- **Presse-papiers sans secrets** : ce qui ressemble à un mot de passe, une clé d'API, un jeton
  ou un code de récupération n'est plus jamais gardé dans l'historique ni proposé à un modèle
  (avant : seulement les copies marquées par un gestionnaire de mots de passe) ; ceux déjà
  enregistrés sont effacés au démarrage. Les copies en UTF-16 sont lues correctement.
- **Mises à jour du système pilotées** : L Katta compte les mises à jour en attente et propose
  « Lancer la mise à jour » (20 paquets ou plus, au plus tous les trois jours) ; il la lance dans
  un terminal visible (paru, yay, pacman, apt, dnf ou zypper, puis Flatpak), suit la fin et fait
  le bilan : paquets mis à jour, nouveau noyau (redémarrer), fichiers .pacnew à fusionner. Coupée
  par un miroir lent ou le réseau : « Relancer » d'un clic. Une demande « mets à jour » dans la
  bulle prend ce chemin, côté Discussion aussi.
- **Échéances repérées** : une notification qui annonce une date à ne pas manquer (« Travail à
  rendre — Nov 30, Tomorrow », « réunion mardi à 14 h 30 », « date limite : 15 janvier »), en
  français ou en anglais, fait proposer un rappel d'un clic (la veille à 18 h, ou une heure avant),
  une seule fois. Tout est lu sur place.
- **Résumés de notifications sans bruit** : publicités, mises à jour d'applis du téléphone,
  économiseur de batterie… sont écartés et seulement comptés.
- **Mails de Vivaldi Mail** : sans compte relié, L Katta lit les mails que Vivaldi garde sur la
  machine (lecture seule, boîte de réception des 7 derniers jours, lus et non lus) : « résume
  mes mails », `/mails`, le briefing du matin. Aucun mot de passe d'application à créer.
- Les **échéances des nouveaux mails** (Vivaldi) sont proposées en rappel aussi ; les envois
  publicitaires sont écartés (désinscription en un clic, sauf établissements scolaires et
  administrations), et une date écrite en clair l'emporte sur un jour de la semaine.

## 0.3.6 — 2026-11-21

- **Les mises à jour n'échappent plus** : L Katta vérifie toutes les 6 heures en heure réelle
  (date gardée sur disque, `maj.json`) : la veille de l'ordinateur et les redémarrages ne
  repoussent plus la vérification (un portable mis en veille chaque soir pouvait rester des
  jours sans vérifier, ces heures-là ne comptant pas). Sans réseau, nouvel essai une heure après.
- Une version pas encore installée est **reproposée une fois par jour** (avant : une seule bulle,
  facile à manquer), et les réglages (Démarrage) l'affichent avec un bouton « Installer ».
- Installé par Flatpak ou un paquet : la bulle dit de mettre à jour avec lui, sans bouton qui
  ne marcherait pas.

## 0.3.5 — 2026-11-21

- **L'accueil propose la recherche par le sens** (étape « Cerveau », section « Tes documents ») :
  le modèle d'embedding conseillé pour la machine (`nomic-embed-text`, 275 Mo, ou `bge-m3`,
  1,2 Go, à partir de 16 Go de mémoire), téléchargé seulement sur un clic ; s'il est déjà là,
  l'accueil le dit ; sans Ollama, il reste la recherche par les mots.
- **Réglages › Modèles d'IA › Tes documents** : la même proposition, plus deux réglages
  (joindre les documents aux questions qui en parlent ; chercher aussi par le sens : automatique
  ou non) et l'état de l'index (passages, vecteurs).
- **Correction : la bulle ne s'ouvrait pas quand le maki posait une très longue question**
  (contenu d'un fichier, longue commande) : elle était placée hors de l'écran et seule sa pointe
  restait visible, en longue bande sombre jusqu'à sa tête. La hauteur prévue pour la placer
  compte maintenant les mêmes lignes que la bulle dessinée, et la bulle ne passe jamais
  au-dessus du haut de l'écran.

## 0.3.4 — 2026-11-17

- **Il répond d'après tes documents (RAG local)** : une question qui parle de « mes notes, mon
  cours, mon contrat… » reçoit d'elle-même les meilleurs passages de tes documents ; la réponse
  cite ses sources ([1], [2]), cliquables dans la bulle (fichier et page). Outil
  `documents_passages` pour le modèle, commande `lkatta documents <question>`.
- **Documents lus en entier, découpés en passages** (avec la page pour les PDF, jusqu'à 300
  pages), au lieu des 12 premiers Ko : ce qui est page 20 se retrouve.
- **Recherche souple** : une question en langage courant trouve (les mots vides sont retirés,
  il n'est plus nécessaire que tous les mots soient dans le même fichier).
- **Recherche par le sens, facultative** : si un modèle d'embedding tourne dans Ollama
  (`nomic-embed-text`, `bge-m3`…), les passages reçoivent des vecteurs, calculés au calme
  (90 s au plus par tour, jamais pendant une question), et le classement mêle mots et sens.
  Rien ne quitte la machine ; réglage `documents.vecteurs` (« non » pour couper).
- **S'adapte à la machine et à son utilisateur** : taille de l'index selon la mémoire et la
  place libre (25 Mo par Go de mémoire, 2 % du disque au plus) ; documents rouverts récemment
  (liste commune des bureaux) ou du quotidien lus en entier, vieux livres jamais rouverts
  limités à leur début ; vecteurs des documents récents d'abord ; modèle conseillé selon la mémoire.
- Le premier passage après la mise à jour relit tous les documents une fois (en tâche de fond).

## 0.3.3 — 2026-11-16

- **Le maki saute de fenêtre en fenêtre** : il connaît le haut de toutes les fenêtres visibles
  (script KWin, extension GNOME, X11), ne se pose que sur les parties non recouvertes et bondit
  de l'une à l'autre quand elles sont à sa portée.
- **Plus vivant** : il se réveille seul le matin en bâillant (il dormait jusqu'à ce qu'on le
  touche), bâille de temps en temps le soir, et suit le pointeur des yeux quand il approche.
- **Briefing du jour** : chaque matin (8 h) une bulle « Ta journée » : météo (si une ville est
  réglée : `lkatta regle briefing.ville Antananarivo`, Open-Meteo sans compte), agenda,
  rappels, choses à faire, mails non lus, état de la machine. Chaque soir (18 h) un « Bilan du
  jour » : ce qui est fait, ce qui reste, demain. Pendant une visio ou une absence, la bulle
  attend ton retour (l'accueil aussi). Heures : `briefing.matin_h`, `briefing.soir_h` (0 =
  jamais). À la demande : `lkatta journee`, `lkatta soiree`.
- **Ménage guidé** (`lkatta menage`, ou « fais un peu de ménage » dans la bulle) : caches qui se
  recréent (paru, pip, go-build…), compilations de projets inactifs depuis 30 jours (target,
  node_modules, .next…), gros fichiers anciens et téléchargements inachevés, corbeille. Rien ne
  part sans accord ; ce qui ne se recrée pas va à la corbeille ; jamais dans un dossier
  Syncthing ni dans une arborescence système ; journal dans `menage.log`.
- **Sauvegardes planifiées** vers un disque ou un partage monté : `lkatta regle
  sauvegarde.destination /chemin`, copies datées par rsync (les fichiers inchangés ne
  reprennent pas de place), à basse priorité, `garder` copies (5) ; bulle si le disque manque
  depuis trop longtemps. `lkatta sauvegarde` (état), `lkatta sauvegarde maintenant`.
- **Maki plus mignon et plus vivant**, pour les six espèces : vraies petites mains aux doigts
  écartés au bout de bras pliés (au lieu d'une tige terminée par une boule), yeux plus grands
  avec deux reflets, tête un peu plus grosse, truffe arrondie, bouche en ω, joues roses, duvet
  de joue, collerettes duveteuses, contours de la couleur du pelage, volume par ombre et reflet.
  Queue dessinée en ruban (quelques remplissages au lieu de 57 traits) : le dessin ne coûte que
  6 % de plus qu'avant (1,80 ms contre 1,69 ms par image dans `cout_dessin`).
- **Dépôt Flatpak** : `flatpak remote-add --user lkatta https://raantss18.github.io/L-Katta/flatpak/lkatta.flatpakrepo`
  puis `flatpak install --user lkatta io.github.raantss18.LKatta` ; les versions suivantes arrivent
  avec `flatpak update`. Le dépôt est signé (clé GPG du dépôt) et servi par le site.
  `tool/depot-flatpak.sh` signe aussi les branches appstream laissées sans signature par
  flatpak-builder : sans cela `flatpak update` affichait une erreur et Discover ou GNOME
  Logiciels ne voyaient pas la fiche de l'app. Le site montre l'installation par le dépôt.

## 0.3.2 — 2026-11-15

- **Côté Code : un seul accord par dossier.** Au premier fichier écrit ou à la première
  commande dans un projet, L Katta demande une fois s'il peut y travailler librement ; ensuite
  il ne demande plus rien pour ce qui reste dans ce dossier et ses sous-dossiers, quel que soit
  le modèle qui répond. Les commandes tournent dans un bac à sable (bubblewrap) : pas d'Internet,
  écriture dans le projet seulement, dossiers interdits masqués. L'ancienne version d'un fichier
  remplacé est gardée dans `~/.local/share/lkatta/sauvegardes/`.
- **Toujours demandé** : supprimer ou écraser sans retour (`rm`, `git reset --hard`, `git clean`…),
  publier ou sortir de la machine (`git push`, `curl`, `ssh`…), paquets, services, administrateur,
  tout ce qui est hors du projet. `autonomie = false` dans `regles.toml` remet une question
  par action.

## 0.3.1 — 2026-11-15

- **Correction importante** : le binaire et l'AppImage exigeaient glibc 2.43, donc ne
  démarraient que sur les distributions les plus récentes (Arch). Ils démarrent maintenant avec
  glibc 2.35 ou plus (Ubuntu 22.04, Debian 12, Fedora…) ; chaque publication le vérifie.
- **Arch Linux** : paquets AUR `lkatta-bin` (binaire de la version) et `lkatta` (compilé),
  prêts dans `packaging/aur` (mise en ligne sur l'AUR à venir).
- **Flatpak** : paquet `.flatpak` joint à la version (`flatpak install --user LKatta-…flatpak`) ;
  les programmes de la machine passent par `flatpak-spawn --host`, mêmes dossiers de réglages
  que l'AppImage, nom du système lu sur la machine.
- Installé par un gestionnaire de paquets (pacman, Flatpak) : L Katta ne se remplace plus lui-même,
  il signale la nouvelle version.

## 0.3.0 — 2026-11-15

- **GNOME** : une petite extension, installée quand tu tapes `/gnome`, permet au maki de voir
  tes fenêtres sous GNOME (applications Wayland comprises) : il se cache devant une vidéo en
  plein écran, se tait en visio, grimpe sur les fenêtres, et peut les mettre au premier plan,
  les réduire, les agrandir ou les fermer à ta demande. `/gnome retirer` l'enlève.
- **GNOME** : le raccourci qui ouvre la bulle (Meta+K par défaut) marche aussi sous GNOME
  (raccourci personnalisé, visible dans Paramètres › Clavier) ; « Ne pas déranger » de GNOME
  fait taire le maki ; avec une échelle fractionnaire (125 %, 150 %…), il trouve quand même
  la bonne place des fenêtres.

## 0.2.9 — 2026-11-15

- **Glisser-déposer sous X11** : un fichier glissé depuis le gestionnaire de fichiers (Thunar,
  Nemo, Caja, Dolphin…) et lâché sur le maki ou sur la bulle est joint à la question, comme
  sous Wayland.
- Correction : sous X11, le maki s'arrête quand la session se ferme au lieu d'occuper le
  processeur.

## 0.2.8 — 2026-11-15

- **Bureaux X11 complets** : les accents se tapent comme ailleurs (touches mortes ^ ¨ `,
  AltGr, touche Compose, ta disposition de clavier) ; le maki voit la fenêtre active (il se
  cache devant une vidéo en plein écran, se tait en visio, grimpe sur les fenêtres) et peut
  lister, mettre au premier plan, réduire, agrandir et fermer les fenêtres ; il reste hors des
  panneaux ; le pointeur prend la forme du thème ; copier-coller par xclip ou xsel.
- Correction : un deuxième L Katta lancé à côté (essai, autre affichage) ne prend plus au
  maki en marche son lien avec le bureau (il ne voyait plus la fenêtre active).

## 0.2.7 — 2026-11-15

- **L Katta sur les bureaux X11** (XFCE, Cinnamon, MATE, i3, KDE en X11), et sur GNOME par
  Xwayland : le même maki, les mêmes bulles, la même discussion, dans une fenêtre transparente
  au-dessus de tout qui ne prend les clics que sur lui. Il choisit seul : Wayland quand c'est
  possible, sinon X11.

## 0.2.6 — 2026-11-14

- **Fenêtres sur tous les bureaux Wayland modernes** : par le protocole standard
  (wlr-foreign-toplevel), reconnu par Hyprland, Sway, niri, COSMIC, Wayfire, labwc, river… Le
  maki sait quelle fenêtre est active : il se cache devant une vidéo en plein écran, se tait en
  visio, lit la bonne fenêtre avec `/lis` ; et il peut lister, mettre au premier plan, réduire,
  agrandir et fermer les fenêtres, sans outil propre au bureau. (KDE garde son script KWin.)

## 0.2.5 — 2026-11-14

- **Il s'adapte à ton bureau et à tes applications.** Au premier démarrage, il fait le tour :
  bureau et session, navigateur, messagerie, lecteur PDF, visionneuse d'images, éditeur de
  texte, gestionnaire de fichiers, lecteurs vidéo et musique (tes choix par défaut), terminal,
  outil de capture et de fenêtres. Il en parle par leur nom, s'en sert, et te montre ce qu'il a
  trouvé dans l'accueil. Tout est dans `~/.config/lkatta/environnement.toml`, que tu peux
  corriger ; `/machine` le montre, `/machine revoir` refait le tour.
- **Ton terminal**, quel qu'il soit : Konsole, GNOME Terminal, Console, Ptyxis, kitty,
  Alacritty, foot, WezTerm, Ghostty, Xfce Terminal, Tilix, Terminator… (et non plus seulement
  Konsole) ; il vit à part et survit à un redémarrage du maki.
- **Fenêtres sous Hyprland et Sway** (lister, mettre au premier plan, réduire, agrandir,
  fermer, changer de bureau), en plus de KDE.

## 0.2.4 — 2026-11-14

- **Il lit la fenêtre que tu regardes, sans capture d'image.** `/lis [question]` (ou quand tu
  parles de « ce document », « cette page ») : le texte de la fenêtre active passe par
  l'accessibilité du bureau (AT-SPI) — plus rapide, plus juste pour le texte, et aucune image
  n'est envoyée à un modèle de vision. Marche avec les applications KDE, GNOME, Firefox,
  Chromium, LibreOffice… Ton accord est demandé avant que le texte parte vers le modèle, et les
  fenêtres protégées par les règles ne sont jamais lues.
- L'accessibilité est souvent coupée par défaut : un réglage (Démarrage) l'active ou la coupe.
  Sans elle, il se rabat sur la capture d'écran.
- **Capture d'écran sur tous les bureaux** : Spectacle (KDE), grim (Sway, Hyprland…) ou
  gnome-screenshot.
- `lkatta lire-fenetre` affiche le texte de la fenêtre active dans le terminal.

## 0.2.3 — 2026-11-14

- **Correction : un terminal ouvert par L Katta n'est plus coupé quand le maki redémarre**
  (mise à jour, relance) : il vit désormais à part, dans sa propre unité systemd. Une mise à
  jour du système lancée depuis la bulle pouvait être interrompue.

- **Glisser-déposer** : un fichier glissé depuis le gestionnaire de fichiers (Dolphin, Fichiers,
  Thunar…) et lâché sur la bulle ou sur le maki est joint à la question, comme avec le
  trombone. Pendant le survol, la bulle devient une zone de dépôt ; bulle fermée, le maki
  propose de le prendre et ouvre la bulle quand on le lâche.
- La vidéo de présentation montre le glisser-déposer.

## 0.2.2 — 2026-11-14

- **Joindre des fichiers à une question** : un trombone au bout de la saisie (ou Ctrl+O) ouvre
  la fenêtre « Ouvrir » habituelle du bureau (portail du système : KDE, GNOME, Sway… ; sinon
  zenity, yad ou kdialog). Les fichiers attendent en pastilles sous la discussion (× pour en
  retirer un) et partent avec la question : il lit le texte et les PDF directement, et garde le
  chemin des autres pour ses outils (joindre à un mail, ranger…). Les emplacements interdits par
  les règles sont refusés. Après « Arrêter », les fichiers reviennent avec la question.
- La vidéo de présentation montre le trombone.

## 0.2.1 — 2026-11-14

- **Versions signées.** Chaque version est maintenant signée par une clé que seul l'auteur
  détient (Ed25519), et L Katta vérifie cette signature avant d'installer une mise à jour.
  Jusqu'ici, il vérifiait une empreinte publiée au même endroit que le fichier : cela
  protégeait d'un téléchargement abîmé, pas d'un compte piraté. Une version sans signature
  valide est désormais refusée.

## 0.2.0 — 2026-11-14

- **Il retrouve tes fichiers par leur contenu.** Un index local (tout reste sur la machine) des
  noms et du contenu de tes textes, notes, code et PDF : « le document où je parlais du
  budget » répond en un instant. Construit par un fil de priorité minimale, quelques minutes
  après le démarrage, puis mis à jour toutes les 6 heures en ne relisant que ce qui a changé.
  Dans un projet (dépôt, sources, SDK), seuls les documents entrent ; les dossiers cachés, de
  fabrication et ceux interdits par les règles ne sont jamais lus. Se
  coupe dans les réglages (l'index est alors effacé). Commande `/trouve` (ou `lkatta trouve`).
- **Inventaire de la machine** (`/inventaire`) : système, bureau, processeur, mémoire, cartes
  graphiques, batterie, disques, écrans, logiciels installés (pacman, apt, dnf, zypper,
  Flatpak, Snap, Nix…), modèle local conseillé.
- **Liste de choses à faire** (`/afaire`), avec échéances : celles du jour et en retard
  apparaissent dans l'accueil. **Rappels qui reviennent** : chaque jour, semaine, mois, ou du
  lundi au vendredi.
- **Mails** : répondre (à l'expéditeur ou à tous, avec la citation et le fil de discussion),
  ranger un brouillon dans le dossier Brouillons du serveur pour le relire avant l'envoi,
  joindre des fichiers (montrés avant l'envoi), voir et enregistrer les pièces jointes reçues
  dans Téléchargements (après accord ; un nom de fichier choisi par l'expéditeur ne sort jamais
  de ce dossier).
- **Agenda** : il ajoute un événement (et te prévient avant), le retire, et fournit une
  invitation .ics à joindre à un mail ; il ajoute un contact au carnet.

- **Sécurité renforcée** après un audit complet (détail dans `docs/SECURITE.md`) : les commandes
  « lecture seule » ne peuvent plus rien lancer ni écrire sans accord, les dossiers sensibles
  (clés, trousseaux, cookies, identifiants) sont protégés d'office et sans contournement, les
  adresses du réseau local sont refusées, les mails ne peuvent plus recevoir d'en-tête caché,
  chaque demande d'accord montre ce qui va vraiment être fait, et une touche tapée par
  mégarde ne valide plus rien. Aucune vulnérabilité connue dans les dépendances.
- **Vidéo de présentation** (2 minutes) dessinée par l'application elle-même :
  `lkatta apercu-film sortie.mp4`.

## 0.1.9 — 2026-11-14

- **Le maki ne danse plus au ralenti.** Au calme ou bulle ouverte, il ne se redessine que
  quelques fois par seconde, et chaque image n'avançait son horloge que de 50 ms : la danse
  tournait à moitié de sa vitesse, au cinquième bulle ouverte. Le temps réel est maintenant
  suivi, par petits pas, et la danse a sa cadence fluide.
- **Cadence réglée sur la machine** : L Katta mesure ce que coûte une image et ne prend jamais
  plus d'un quart d'un cœur du processeur pour dessiner ; sur une machine modeste, les
  mouvements gardent leur vitesse, seule la finesse baisse.
- **Modèle local pour 8 Go de mémoire et une petite carte graphique (2 Go)** : il conseille
  maintenant qwen3:1.7b, qui tient entier dans la carte (bien plus rapide), au lieu de qwen3:4b
  coupé entre carte et processeur ; sans carte, au plus 40 % de la mémoire.

## 0.1.8 — 2026-11-14

- **Correction importante : la mémoire ne gonfle plus.** Quand l'écran était éteint ou la
  session verrouillée, chaque image réservait un nouveau tampon que l'écran ne rendait jamais :
  en une journée, jusqu'à 11 Go, et le système finissait par tuer des programmes. Désormais deux
  tampons réutilisés (environ 16 Mo en tout), et un garde-fou : au-delà de 500 Mo, L Katta le
  note et se relance proprement au lieu de faire tomber la machine.
- **Bouton Arrêter** pendant qu'il réfléchit (le temps écoulé s'affiche) ; Échap fait pareil.
  L'arrêt est réel : la réponse en cours est coupée, plus aucune action n'est faite sur
  l'ordinateur, ce qui était déjà écrit reste affiché, et **la question revient dans la saisie**
  pour être corrigée et renvoyée.
- **Deux côtés, un interrupteur Discussion · Code** en haut de la bulle :
  - *Discussion* : le divers (questions, idées, rédaction, web, mails, agenda). Il peut regarder
    un fichier, jamais le modifier ni lancer de commande. La loupe allume la recherche approfondie.
  - *Code* : manipuler fichiers et système dans le **dossier d'un projet**, affiché sous l'en-tête.
    Commandes et chemins relatifs partent de ce dossier ; plan, actions, compte rendu ; toujours
    une confirmation avant de modifier.
- **Fils de discussion et historique** : chaque conversation est un fil, avec un titre trouvé
  tout seul. Bouton horloge (ou un clic sur le titre du fil) : côté Discussion, les fils rangés
  par date ; côté Code, par projet. Recherche par le sens, nouveau fil, autre projet, fil à la
  corbeille (avec confirmation). Chaque fil a sa propre mémoire : deux sujets ne se mélangent plus.
  La discussion d'avant devient le premier fil.
- Commandes : `/code`, `/discussion`, `/dossier <chemin>`, `/fils`, `/nouveau` (nouveau fil).

## 0.1.7 — 2026-11-10

- **Les émojis s'affichent** dans les bulles (un carré les remplaçait) : dessinés à l'encre,
  comme le reste du carnet (police Noto Emoji intégrée). Les signes invisibles qui les
  accompagnent ne laissent plus de carré, et la coche, les flèches et les puces viennent d'une
  police du système qui les a vraiment.
- Correction : sur une connexion lente, la mise à jour automatique abandonnait au bout de 2
  minutes. Elle patiente maintenant jusqu'à 30 minutes, tant que le serveur répond.

## 0.1.6 — 2026-11-10

- **La bulle est 5 à 10 fois plus rapide à dessiner** (34 → 3,5 ms par image en discussion,
  66 → 7 ms sur l'onglet le plus chargé), sans rien changer à son apparence : la feuille de papier
  est dessinée une fois par taille puis recopiée, et son grain se calcule pixel par pixel. Un clic
  ou un défilement s'affiche tout de suite (il attendait jusqu'à 250 ms).
- **Manipuler l'ordinateur**, avec des garde-fous appliqués par le code (docs/CONTROLE.md) :
  fenêtres (premier plan, réduire, agrandir, fermer, bureau virtuel), taper un texte, raccourcis
  clavier, son, lecteurs multimédias, luminosité.
  - Réglage *Contrôle de l'ordinateur* : Me demander, Confiance ou Jamais. Fermer, taper et les
    raccourcis sont toujours demandés, avec la fenêtre et le texte exacts.
  - Jamais dans les gestionnaires de mots de passe, les banques, le mobile money ou les pages de
    connexion. Jamais de secret tapé, ni de Ctrl+Alt+Suppr.
  - 25 actions au plus par demande ; **Échap** arrête tout pendant qu'il travaille.

## 0.1.5 — 2026-11-10

- **Correction : la clé Anthropic et « payants en premier »** donnaient « Aucun moteur n'a
  répondu » : les modèles Claude récents refusent le réglage `temperature` (il n'est plus
  envoyé), la chaîne d'essais était faite seulement de modèles payants (désormais 2 au plus, puis
  des gratuits), et le modèle local sans outils (gemma3) est réinterrogé sans outils.
- **Toutes les petites bulles se ferment quand on travaille ailleurs** (autre fenêtre, bureau,
  changement de bureau virtuel, pointeur qui quitte la bulle après l'avoir survolée).
- **Lire l'écran** : `/ecran [question]`, `lkatta regarder`, et l'outil `regarder_ecran` (avec
  accord) ; capture Spectacle, maki invisible pendant la capture, modèle de vision gratuit.
- **Notifications** écoutées localement et gardées 24 h : `/notifs` les résume ; au retour d'une
  absence ou d'une visio, leur compte par application.
- **Texte copié** : Traduire, Résumer, Corriger, Expliquer d'un clic dans la bulle (et `/traduis`,
  `/resume`, `/corrige`, `/explique`).
- **Mémoire de discussion** (idées de Tontolo et mi-saina, docs/MEMOIRE.md) : fiche qui résume le
  début des longues discussions ; souvenirs durables notés tous les 4 tours, rappelés seulement
  quand ils concernent la question (`/souvenirs`, `/oublie`) ; anciens échanges proches retrouvés
  par le sens, sans réseau ; `/historique` trouve aussi les mots voisins. Jamais de clé, mot de
  passe ni numéro de carte en mémoire ni dans le journal.
- **Moteur plus robuste** : délais `Retry-After` respectés, crédit épuisé reconnu, conversation trop
  longue sans pénalité, réponse vide = échec, hors ligne → modèle local directement, abandon après
  200 s perdues ; appels d'outils identiques non refaits, dernière étape sans outils, discussion
  ajustée à un budget sans séparer un outil de son résultat.
- **Le maki monte sur la fenêtre active** (numéro) : il saute sur son bord haut s'il y a la
  place, y flâne, la suit quand on la déplace, saute en bas quand on change de fenêtre ou
  quand elle disparaît. Il reste au-dessus du cadre : le contenu n'est jamais caché.
- **Bilan de la semaine** (le lundi à partir de 9 h, et `/bilan`, `lkatta bilan`) : place libre,
  cache, corbeille, mises à jour, problèmes repérés.
- Un message tapé pendant qu'il réfléchit n'est plus perdu : il passe juste après.
- Une réponse coupée faute de place est poursuivie automatiquement (2 fois au plus).
- Réflexion écrite sur une version Android (docs/ANDROID.md).

## 0.1.4 — 2026-11-09

- **Nouvelle allure de la bulle : une page de carnet de naturaliste.** Papier vieilli aux
  bords légèrement déchirés, rousseurs et grain ; encre ferrogallique. Thème sombre « à la
  veillée ». Un seul accent, le vert du ravinala, pour ce qui agit ; le rouge latérite ne
  sert qu'aux erreurs. Les petites bulles de message sont sur le même papier.
- **Plus lisible** : texte en Atkinson Hyperlegible (conçue pour la lisibilité), titres en
  Alegreya, polices intégrées (même rendu partout) ; tailles et espacements agrandis,
  contrastes AA (texte principal à plus de 12:1).
- Réglages : onglets soulignés au lieu de pastilles, titres de section en minuscules,
  champs écrits sur une ligne comme dans un carnet.
- **La bulle se referme quand on clique ailleurs** (autre fenêtre, bureau). Elle reste
  ouverte pendant une question Oui/Non, pendant l'accueil, et après avoir ouvert une page
  ou un fichier dont on doit revenir avec un copier-coller.
- Correction : le surveillant du presse-papiers ne reste plus orphelin après une relance.

## 0.1.3 — 2026-11-09

- **Assistant de premier lancement** dans la bulle, en cinq étapes : langue, prénom,
  personnage (vignettes des six lémuriens), discrétion, mails et agenda. « Passer » ou la
  croix le referment pour de bon ; `/accueil` (`/welcome`) le relance. Les installations
  existantes ne le voient pas.
- **Rappels en anglais** : « in 10 minutes », « tomorrow at 9am », « 6:30 pm », « 2 hours »,
  « 3 days », « 1 week » (et « semaine » en français), dans la bulle comme en ligne de commande.
- **Intégration continue GitHub** : tests à chaque envoi ; à chaque étiquette de version,
  l'AppImage est fabriquée sur une machine propre (artefact du flux).
- **Recherche approfondie** (`/cherche question`, pastille « Recherche » de la bulle,
  `lkatta chercher`) : plusieurs requêtes, pages lues en parallèle (deux au plus par site),
  un second tour si une information manque, réponse qui cite ses sources numérotées.
- **Mode agent** (`/agent tâche`, pastille « Agent », `lkatta agent`) : plan, enchaînement des
  outils jusqu'au bout (30 étapes), vérification, compte rendu. Les confirmations et règles
  strictes restent les mêmes.
- **Modèle local de secours** choisi d'après la machine (mémoire, carte graphique NVIDIA ou
  AMD) : `qwen3` de 0.6b à 14b via Ollama, téléchargé d'un clic (réglages › Modèles d'IA,
  étape « Cerveau » de l'accueil, `/local`). Il est essayé en dernier quand les modèles en
  ligne ne répondent pas, ou sans réseau.
- **Fournisseurs payants** : Anthropic (Claude), OpenAI, DeepSeek, xAI (Grok) ; clé dans le
  trousseau. Leurs modèles ne servent que choisis dans la liste, ou en premier si l'on active
  « Utiliser mes modèles payants en premier » : jamais de facturation par surprise.
- Correction : un changement de personnage pendant que le maki réfléchissait n'était jamais
  appliqué.

## 0.1.2 — 2026-11-09

- **Correction : le maki ne monte plus au milieu de l'écran** quand on ouvre sa bulle ou ses
  réglages. Avec deux écrans l'un au-dessus de l'autre, la bulle qui grandit jusqu'au bord
  « touchait » l'écran voisin et le maki prenait le sol de cet écran-là.
- `LKATTA_DEBUG=1` journalise la géométrie (écran, zone, surface, position du maki).

## 0.1.1 — 2026-11-09

- **Chaque lémurien a sa personnalité**, d'après ses mœurs :
  - **nocturnes** (aye-aye, microcèbe) : siestes et paupières lourdes le jour, plus vifs le soir ;
  - **arboricoles** (aye-aye, indri, vari, microcèbe, sifaka) : ils retournent dans leur arbre
    au bord de l'écran et y restent perchés ; le catta, lui, vit surtout au sol ;
  - **leurs émotions à leur façon** : le catta danse et met les mains sur les hanches, le
    sifaka danse de côté, l'indri chante, l'aye-aye tapote de son long doigt, le vari crie,
    le microcèbe ouvre de grands yeux ; seuls catta, sifaka et indri se tiennent debout —
    les autres parlent et boudent assis (oreilles couchées, sourcils froncés).

## 0.1.0 — 2026-11-09

- **L Katta parle anglais** : bulles, réglages, astuces, rappels, mails, agenda, mises à
  jour, confirmations et ligne de commande. Réglage « Langue » (onglet Assistant) :
  comme le système, français ou English ; le maki répond alors dans cette langue. Les
  commandes ont aussi leur nom anglais (`/settings`, `/history`, `/help`, `lkatta help`…).
  Une installation existante reste en français.
- **Nouvelle allure** : le maki est redessiné au style de l'identité visuelle de L Katta —
  contour sombre épais, grosse tête de trois quarts, grands yeux orangés dans leurs taches
  sombres, masque et ventre clairs, queue épaisse ; les six espèces suivent le même style.
- **Ses émotions** : debout, il parle quand une bulle s'affiche ou qu'une réponse s'écrit ;
  mains sur les hanches quand il a fini ; il danse si tu le caresses longtemps ; il boude,
  bras croisés, quand tu refuses ce qu'il propose.
- **À propos** : nouvel onglet des réglages, `/apropos`, `lkatta apropos` — version,
  licence et coordonnées de l'autrice.
- **Site en anglais** : https://raantss18.github.io/L-Katta/en/ (sélecteur FR · EN).

## 0.0.9 — 2026-11-09

- **Il ne bouge plus pendant qu'on discute** : bulle ouverte ou réponse en cours, il reste
  assis (plus de marche, de numéro, de changement d'écran ou de bureau, de relance).
- **Plus de discussion perdue** : la question et chaque commande lancée sont gardées au fur
  et à mesure ; si le maki s'arrête en plein travail, la bulle les remontre à son retour.
- **Réponses au fil de l'eau** : le texte s'écrit dans la bulle pendant qu'il arrive (et
  dans `lkatta demander`), appels d'outils compris.
- **Markdown dans la bulle** : titres, listes, **gras**, `code`, blocs de code en police
  fixe, liens soulignés qui s'ouvrent d'un clic. Un clic sur une réponse copie le texte
  sans les marques.
- **Vraie saisie** : curseur déplaçable (flèches, Début, Fin, Ctrl + flèches), sélection
  (Maj, Ctrl+A, clic), copier, couper, coller, Suppr.
- **Meta+K** ouvre la bulle, clavier prêt (réglable : `maki.raccourci`, vide = aucun ;
  visible dans Configuration › Raccourcis).
- **/historique** liste les derniers échanges ; `/historique mots` cherche plus loin.
- Correction : les moniteurs `gdbus` ne restent plus orphelins à chaque relance.
- Correction : en ouvrant les réglages, le maki ne remonte plus vers le milieu de l'écran.
- Site de présentation : https://raantss18.github.io/L-Katta/

## 0.0.8 — 2026-11-09 (incluse dans 0.0.9)

- **Discrétion intelligente** : un petit script KWin lui dit quelle fenêtre est active.
  Plein écran sur son écran → il se cache ; visio, présentation, « Ne pas déranger » ou
  micro en cours → il se tait et garde astuces, mails et nouvelles pour plus tard.
- **Il dort quand tu t'absentes** (5 min sans clavier ni souris) et, à ton retour, résume
  ce qu'il a mis de côté.
- **Il s'écarte de la fenêtre active** : il prend le bord qu'elle ne couvre pas.

## 0.0.7 — 2026-11-08

- **Animation bien plus fluide**, même sur une machine modeste : une image coûte ~2 ms au
  lieu de ~36 (composition limitée au personnage, bulles mises en cache, conversion des
  couleurs par mots, surface déplacée seulement quand il le faut, rythme calé sur
  l'affichage du compositeur ; 60 images/s pour les mouvements rapides, 30 sinon).
  `LKATTA_PERF=1` affiche le temps par image.
- **Il grimpe à une liane** : quand il monte le long d'un bord ou vers l'écran du dessus,
  une liane se déroule depuis le haut ; il y grimpe debout, une main après l'autre, puis
  elle se rembobine. Au tronc de l'arbre, même façon de grimper.

## 0.0.6 — 2026-11-08

- **Rendu net et lisible** : dessin à la densité réelle de chaque écran (2× sur un écran à
  125 %), texte et bulles plus grands (× 1,2 par défaut, réglable : « Taille du texte »).
- **Plus rien de coupé** : la zone de dessin s'agrandit selon le contenu ; le panneau de
  réglages s'ajuste à chaque onglet, avec une vraie barre de défilement ; la bulle se pose
  au-dessus du personnage (oreilles comprises).
- **Il te suit d'un écran à l'autre** : sur l'écran où tu travailles (souris, fenêtre
  active selon KWin), par un saut si les écrans se touchent, sinon dans un petit nuage ;
  et tu peux l'emporter d'un écran à l'autre en le glissant. Réglable dans Apparence.

## 0.0.5 — 2026-11-08

- **Mails et agenda le plus simplement possible** : onglet Mails guidé (Gmail en
  2 étapes avec la page Google ouverte d'un clic ; Google Agenda par l'adresse iCal
  secrète). Le mot de passe d'application s'accepte avec ou sans espaces.
- **Lecture sans effort** : bulle « Nouveau mail » (bouton Résumer), agenda du jour dans
  l'accueil, alerte avant chaque rendez-vous (15 min, réglable) ; `/mails` et `/agenda`.
- **Relance fiable** après changement d'espèce ou de taille (le maki ne disparaît plus).
- Personnalité par défaut neutre sur l'espèce ; sudo dans un terminal visible.

## 0.0.4 — 2026-11-08

- **Panneau de réglages** dans la bulle (roue dentée ou `/reglages`) : Assistant, Bulles,
  Apparence, Démarrage, Mails, Clés d'API. Appliqué tout de suite.
- **Clés d'API comme dans Tontolo** : OpenRouter, Groq, Gemini, Mistral, Cerebras,
  GitHub Models, SambaNova, NVIDIA, Together, Hugging Face ; « Obtenir une clé », clé dans
  le trousseau, modèles ajoutés au moteur intégré.
- **Mails depuis le panneau** : ajouter, tester, retirer ; agenda et contacts.
- **Thème des bulles** : comme KDE, clair ou sombre.
- **Sécurité** : les clés ne sont plus jamais écrites dans le catalogue ; clé invalide
  ignorée ; clé refusée = fournisseur en pause 12 h.
- **AppImage** : plus de fenêtre AppImageLauncher (démarrage, relance, mise à jour).

## 0.0.3 — 2026-11-08

- **Indépendant de Tontolo** : moteur d'IA intégré, porté de Tontolo. Il choisit seul le
  meilleur modèle gratuit selon la demande, passe au suivant s'il est saturé et apprend
  lesquels sont fiables. Aucun compte requis : fournisseurs gratuits sans clé (LLM7,
  OVHcloud, Kilo, Pollinations), plus OpenRouter si une clé existe et Ollama en local.
  Catalogue de secours embarqué, rafraîchi en ligne toutes les 12 h (`lkatta catalogue`).
- **Sélecteur de modèles** dans la bulle, comme dans Tontolo : catégories triées par
  qualité, « Automatique » en premier, modèles en pause ou sans outils signalés.
- **AppImage** : tout en un seul fichier (`LKatta-0.0.3-x86_64.AppImage`) ; installation
  et mises à jour de l'AppImage elle-même.

## 0.0.2 — 2026-11-08

- **Six lémuriens au choix**, chacun avec son allure et sa démarche : maki catta, propithèque
  (danse de côté debout), indri (bonds debout, chant), aye-aye (doigt qui tapote, paupières
  lourdes le jour), microcèbe (trottine par à-coups), vari (collerette, cris).
  `/especes`, `/regle espece …` : il se transforme dans un nuage.
- **Plus sobre** : il s'arrête et s'assoit dès qu'il a quelque chose à dire ; moins de
  promenades, numéros espacés de 15 min, réactions sans bonds.
- **Bulles soignées** : accueil selon le moment, astuces sans répétition, rappels, alertes,
  nouvelles, réponses ; icône et couleur par genre, texte qui s'écrit, boutons utiles
  (« Dans 10 min », « Qu'en faire ? »…) ; expressions et réactions du maki.
- **Règles strictes** par machine (`/etc/lkatta`) et par utilisateur (`~/.config/lkatta`),
  en tête du prompt et appliquées par le code ; contenus externes marqués comme données.
- **Konsole** : lancer une commande dans un onglet visible (sudo tapé par l'utilisateur),
  lire le terminal, y écrire.
- **Mails** IMAP/SMTP (trousseau, lecture sans marquer lu, envoi validé), **agenda** iCal,
  **contacts** vCard.
- **Réglages** depuis la bulle et le terminal : `/reglages`, `/regle`, `/modeles`.
- **Mise à jour interne** vérifiée par SHA-256 (`lkatta maj`, bouton dans une bulle) et
  **démarrage automatique** réglable (`lkatta demarrage on|off`).

## 0.0.1 — 2026-11-08

Première release : le maki est là.

- Maki catta vectoriel qui vit sur le bureau (Wayland layer-shell, KDE Plasma) : marche,
  bonds, étirements, grattage, sommeil la nuit ; physique 2D avec rebonds et redressement.
- Numéros : arbre qui pousse et où il grimpe, escalade des bords, suspendu en haut de l'écran
  puis lâché, téléportation dans un nuage, salto. Glisser-lancer n'importe où.
- Reste près des bords pour laisser la zone de travail libre ; passe d'un écran à l'autre ;
  retient sa place sur chaque bureau virtuel KDE.
- Bulle de discussion sans fenêtre (le clavier seulement après un clic dedans).
- Cerveau : moteur Tontolo démarré tout seul, repli OpenRouter gratuit puis Ollama ;
  25 outils (système, santé, fichiers, commandes confirmées, applications, web, actualités,
  rappels, presse-papiers, mémoire, bureaux virtuels).
- Outils repris de mi-saina et portés en Rust : bilan de santé, diagnostics de commandes,
  garde-fous, applications par nom approximatif, mémoire des préférences.

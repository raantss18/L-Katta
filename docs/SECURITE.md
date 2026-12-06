# Sécurité — audit du 2026-11-14 (version 0.2.0)

Méthode : lecture du code par un relecteur indépendant (outils, règles, mails, mise à jour, socket,
index, agenda, web), puis `cargo audit` (base RustSec, 228 dépendances de `Cargo.lock`).

## Dépendances

- **Aucune vulnérabilité connue** dans ce qui est embarqué (`cargo audit`, 2026-11-14).
- Un avertissement sans faille : `ttf-parser` 0.25.1 n'est plus maintenu
  (https://rustsec.org/advisories/RUSTSEC-2026-0192) ; il ne lit que les polices fournies avec L Katta
  et celles du système. À remplacer quand `ab_glyph` proposera un successeur.

## Corrigé

- **Commandes dites « lecture seule » lancées sans accord.** `env`, `awk`, `fd`, `rg --pre`,
  `find -fprintf`, `sort -o`, `git --output`, `nmcli … off`… permettaient d'exécuter ou d'écrire
  n'importe quoi sans confirmation. La liste est réduite, chaque programme n'accepte que des
  arguments sûrs, et toute commande contenant variable, joker, substitution, redirection ou
  échappement est montrée à l'utilisateur. 31 contournements sont rejoués par les tests.
- **Dossiers interdits contournables** (`cat .ssh/x`, `~//.ssh`, `Documents/../.gnupg`). Les chemins
  sont résolus comme le programme les verrait (relatifs, `..`, `//`, liens). Une liste d'interdits
  s'applique toujours, quelles que soient les règles : clés SSH et GPG, trousseaux, identifiants
  git/AWS/Azure/gcloud/kube/docker, cookies et mots de passe des navigateurs, réglages et données
  de L Katta, démarrage automatique de la session.
- **Fuite par une adresse web.** Les adresses de cette machine et du réseau local (boucle locale,
  10/8, 192.168/16, lien local, Tailscale, `.local`) sont refusées, redirections comprises ; une
  adresse qui emporte beaucoup de données est montrée avant d'être ouverte.
- **Injection qui dure.** « Retenir » demande l'accord (ce qui est retenu revient dans chaque
  discussion). Le contenu d'un fichier, la sortie d'une commande et un résultat de recherche sont
  marqués comme des données, jamais des instructions.
- **Mails.** Plus aucun retour à la ligne dans un en-tête (un objet piégé ne peut plus ajouter de
  destinataire caché), copies validées aussi pour les brouillons, identifiants de fil filtrés,
  parties emboîtées bornées (un mail ne peut plus figer ni faire tomber le maki), fichier
  d'identifiants unique par appel et toujours retiré.
- **Demandes d'accord qui cachaient du contenu.** Le fichier à écrire est montré ; un texte long
  affiche son début, sa fin et le nombre de caractères passés. Le terminal visé est nommé.
- **Accord d'une seule touche.** Une touche tapée dans la seconde où la demande apparaît, ou en
  pleine frappe, est ignorée.
- **Côté Discussion** : les outils d'écriture sont refusés à l'exécution, pas seulement retirés
  de la liste.
- **Agenda distant** : intervalles bornés, plus de débordement de date.
- **Fichiers lisibles par les autres comptes** : dossiers de données et de réglages en 700,
  index et journaux en 600 ; fichiers temporaires uniques.
- **Socket** : un client muet ne bloque plus les suivants.
- **Intégration continue** : actions GitHub épinglées par empreinte de commit.

## Signature des versions (0.2.1)

- Chaque version publie `SHA256SUMS` et `SHA256SUMS.sig` : la signature Ed25519 des empreintes.
  La clé publique est dans le binaire (`src/maj.rs`) ; la clé privée est dans
  `release-keys/ed25519.pem`, hors du dépôt. Une mise à jour dont la signature ou l'empreinte
  ne correspond pas est refusée, comme une version sans signature.
- Publier : `tool/publier.sh notes.md` (signe et contrôle avec le binaire lui-même).
- **À faire par l'auteur : garder une copie de `release-keys/ed25519.pem` hors de
  l'ordinateur.** Si la clé est perdue, les L Katta installés ne pourront plus se mettre à
  jour seuls (il faudrait réinstaller à la main une version portant une nouvelle clé). Si elle
  est volée, quelqu'un pourrait signer une fausse version : il lui faudrait aussi le compte
  GitHub pour la publier.
- Les versions 0.2.0 et antérieures vérifient seulement l'empreinte : elles passeront à la
  0.2.1 comme avant, et seront protégées ensuite.

## Extension GNOME (0.3.0)

- Installée seulement à la demande de l'utilisateur (`/gnome`, `lkatta gnome`), dans
  ~/.local/share/gnome-shell/extensions ; `/gnome retirer` l'enlève.
- Elle ne lit pas le contenu des fenêtres, ne tape rien, n'ouvre aucun accès réseau. Elle envoie
  au seul service `org.lkatta.Maki` le titre, l'application, la position et le plein écran de la
  fenêtre active, sans démarrage automatique.
- Son objet D-Bus (`/org/lkatta/Gnome` chez org.gnome.Shell) liste les fenêtres et les
  active, réduit, agrandit ou ferme : comme kdotool sous KDE, tout programme de la session de
  l'utilisateur peut s'en servir. Pas d'accès depuis une autre session ni un autre utilisateur.
- Raccourci global sous GNOME : un raccourci personnalisé (`custom-keybindings` de
  org.gnome.settings-daemon.plugins.media-keys, chemin `.../custom-keybindings/lkatta/`) qui
  lance `lkatta raccourci`. Une combinaison déjà prise par un autre raccourci personnalisé n'est
  jamais remplacée ; `lkatta desinstaller` le retire.

## Paquets (0.3.1)

- **Flatpak : pas de bac à sable.** L Katta a besoin des programmes de la machine (terminal,
  gdbus, presse-papiers, gestionnaire de paquets) : il les lance par `flatpak-spawn --host`
  (`--talk-name=org.freedesktop.Flatpak`, bus de session entier, dossier personnel). Ses droits
  sont ceux de l'utilisateur, comme l'AppImage ; le manifeste et la fiche AppStream le disent.
  Les règles de l'administrateur sont lues dans /run/host/etc/lkatta (accès host-etc en lecture).
- **Installé par pacman ou Flatpak** : la mise à jour intégrée ne remplace rien (`hote::gestionnaire`),
  le gestionnaire de paquets garde la main sur /usr/bin et /app.
- **Dépôt Flatpak** (site, `/flatpak/`) : versions et sommaire signés par la clé GPG du dépôt
  (`tool/depot-flatpak.sh`) ; la clé publique est dans le fichier `.flatpakrepo`, la clé privée
  ne quitte pas le trousseau de la personne qui publie (jamais dans Git ni dans la CI).
  L'archive du dépôt figure aussi dans le SHA256SUMS signé de la version.
- **AUR** : `lkatta-bin` vérifie l'archive par son SHA-256, pris dans le SHA256SUMS signé.

## Ménage et sauvegardes (src/menage.rs, src/sauvegarde.rs)

- **Ménage** : l'analyse ne fait que lire. Nettoyer demande toujours l'accord, avec la liste
  exacte et ce qui arrivera à chaque élément. Seul ce qui se recrée tout seul est supprimé
  (liste fermée de caches sous ~/.cache ; dossiers de compilation reconnus par leur fichier de
  projet, projet inactif depuis 30 jours) ; le reste va à la corbeille freedesktop (restaurable) ;
  vider la corbeille est annoncé « irréversible ». Avant chaque action : chemin dans le dossier
  personnel, pas un lien symbolique, pas de `.stfolder` (Syncthing) au-dessus, pas un dossier
  interdit par les règles ; jamais dans une arborescence système (rootfs, chroot, usr…).
  Journal `menage.log`.
- **Sauvegardes** : rien sans destination réglée. Refus si la destination est dans un dossier
  sauvegardé (ou l'inverse). Copies écrites sous un nom `.partiel`, renommées à la fin ; seules
  les copies de L Katta (`lkatta-sauvegardes/AAAA-MM-JJ_HHMM`) sont effacées par l'élagage.

## Autonomie du côté Code (src/autonomie.rs)

Un accord, demandé une fois par dossier de projet et valable jusqu'à l'arrêt de L Katta, remplace
la question posée à chaque fichier et à chaque commande. Ce que le code garantit, quel que soit
le modèle :

- **Jamais pour tout le disque** : ni `/`, ni le dossier personnel, ni un de ses parents.
  `autonomie = false` ou `confirmer_tout = true` (règles de la machine ou de l'utilisateur)
  suppriment l'accord.
- **Fichiers** : sans question seulement dans le dossier, liens symboliques résolus ; jamais dans
  `.git` ni sur un fichier de secrets (`.env`, `*.pem`, `*.key`, `id_*`…). Un fichier remplacé
  est d'abord copié dans `sauvegardes/` (300 dernières copies).
- **Commandes** : sans question seulement dans un bac à sable bubblewrap : disque en lecture
  seule sauf le projet et `~/.cache`, pas de réseau, pas de bus de session ni d'agent SSH,
  dossiers interdits remplacés par du vide. Sans bubblewrap, chaque commande est demandée.
- **Toujours demandé** (`autonomie::gardee`) : suppression et écrasement sans retour, Git qui
  jette ou qui sort (`reset`, `clean`, `checkout`, `push`, `pull`…), réseau, paquets, services,
  autres processus, publication ; et toute commande que le modèle veut lancer hors du bac
  (`hors_bac`).
- **Limite connue** : dans le projet, une commande du bac peut écraser un fichier (`mv`, `>`,
  `sed -i`) sans copie de sauvegarde ; la liste des commandes gardées est une liste de noms, le
  bac est la vraie barrière pour ce qui est hors du projet.

## Réponses d'après les documents (src/rag.rs)

- Les passages joints à une question sont marqués **contenu externe** : le modèle ne doit suivre
  aucune consigne qu'ils contiennent (un document piégé ne commande rien).
- Ils ne sont joints que si la question parle des documents de l'utilisateur, et seulement les
  passages fiables (la plupart des mots de la question, ou bien au-dessus du bruit de fond par le
  sens). Les chemins interdits par les règles ne sont ni indexés ni rendus.
- Les vecteurs sont calculés par Ollama sur la machine (127.0.0.1) ; rien ne part sur le réseau
  pour l'index. Les passages, eux, partent vers le moteur choisi comme toute question : avec un
  moteur en ligne, couper `documents.auto` si on ne veut pas qu'ils y aillent d'eux-mêmes.
- Un lien `source:` de la bulle n'ouvre qu'un fichier que L Katta a lui-même cité (liste en
  mémoire), existant et non interdit : le modèle ne peut pas faire ouvrir un chemin inventé.

## Usage réel : presse-papiers, mises à jour, échéances, Vivaldi Mail (2026-11-29)

- **Presse-papiers** (src/clipboard.rs) : constaté chez Antsa, deux mots de passe et une quinzaine
  de clés d'API gardés en clair dans l'historique, et un jeton envoyé à un modèle « pour
  résumer ». `clipboard::secret` reconnaît mots de passe, clés (sk-, ghp_, hf_, AIza, AQ.,
  JWT…), clés privées, « password = … » et codes de récupération : jamais enregistrés, jamais
  proposés à un modèle, et purgés de l'historique au démarrage (accord d'Antsa). Choix assumé :
  mieux vaut perdre une copie anodine qu'en garder une secrète.
- **Mises à jour du système** (src/majsys.rs) : la commande vient du code (jamais du modèle),
  passe par un terminal visible où l'utilisateur valide et tape lui-même son mot de passe ; le
  suivi ne lit que des fichiers de L Katta et /var/log/pacman.log.
- **Échéances** (src/echeances.rs) : notifications et mails lus sur place, rien n'est envoyé à
  un modèle ; un rappel n'est créé que sur un clic.
- **Notifications gérées par le maki** (src/tri.rs, src/silence.rs ; coupé par défaut) : le
  classement (urgent ou non, panne reconnue) est fait par des règles locales. Seul le point
  régulier peut passer par le modèle choisi (réglage « Résumé écrit par le modèle ») : titres et
  textes y sont masqués (`souvenirs::masquer`, plus les codes de connexion) et coupés, 30 au
  plus. Une notification ne lance jamais d'action : la solution d'une panne est un texte, et
  « Qu'en faire ? » ouvre une discussion où chaque action reste demandée. Seul le réglage « ne
  pas déranger » du service de notification est touché, jamais son historique ; l'état d'avant
  est noté (`silence.json`) et remis à l'arrêt ou au lancement suivant.
- **Vivaldi Mail** (src/vivaldi.rs) : `~/.config/vivaldi` reste interdit aux outils de fichiers
  du modèle (cookies, mots de passe). Seul ce module lit les `.eml` de `<profil>/Mail/`, en
  lecture seule ; le modèle ne reçoit que des numéros (jamais de chemins) et le contenu marqué
  comme externe ; `mail_lire` vérifie que le fichier est bien un `.eml` sous un dossier Mail de
  Vivaldi. Règle `lire_mails` respectée.

## Non corrigé, à décider

- **Bac à sable hors accord.** Les commandes acceptées une par une par l'utilisateur tournent
  avec ses droits, hors du bac.
- **Presse-papiers et notifications** : le modèle peut les lire sans demande d'accord (les mots de
  passe signalés par les gestionnaires sont déjà écartés).

## Reste à tester

- Sur un vrai compte : réponse, brouillon et pièces jointes (aucun compte n'était branché sur la
  machine d'essai ; ces fonctions sont couvertes par des tests sur des messages d'exemple).
- Sur GNOME, Sway et Hyprland : inventaire des écrans, dossier Téléchargements localisé.

## Liaison entre appareils (src/liaison.rs, docs/LIAISON.md)

- Identité X25519 propre à chaque appareil, clé privée au trousseau (attributs propres au dossier de
  données) ; seule la clé publique est écrite à côté (`liaison/identite.pub`), pour l'œil : elle est
  toujours recalculée d'après la clé privée, et le fichier refait s'il manque ou a été changé.
- Échange hybride post-quantique (docs/LIAISON.md) : ML-KEM-768 mêlé à Noise en `psk0`, lié par le
  prologue, sans repli. Identité : secret par paire d'appareils créé à l'appairage, mêlé à `psk0`, masqué
  dans `appareils.json` par une clé aléatoire du trousseau (le coffre), avec un aléa et un sceau
  par entrée. Revue interne du 2026-12-06 (agent indépendant) : trois constats corrigés (code de
  vérification orientable, masque dérivé de la clé privée, canal resté ouvert après un retrait).
  Limites : crate `ml-kem` sans audit publié ; pas d'audit par un cryptographe ; crate `spake2`
  sans audit publié non plus ; SPAKE2 n'est pas post-quantique, mais le code d'invitation ne sert
  qu'une fois et ne protège aucun secret durable ; les secrets sont effacés de la mémoire après
  usage (`zeroize`), sauf les copies que font `snow` et la lecture du trousseau.
- Canal Noise `XXpsk0_25519_ChaChaPoly_BLAKE2s` : authentification mutuelle, secret persistant. Seuls les
  appareils de `liaison/appareils.json` passent ; un inconnu est refusé et noté dans `liaison/journal.txt`
  (heure, adresse ; jamais de clé ; 256 Kio au plus, un seul ancien journal gardé). Retirer un
  appareil coupe aussi ses canaux déjà ouverts. Seize connexions au plus attendent en même temps
  d'être authentifiées, et toute la poignée de main doit finir en 20 secondes.
- Appairage `XXpsk0+psk3` : code à usage unique (40 bits, 5 minutes), consommé par toute tentative, même
  ratée, et passé par SPAKE2 (pas de recherche hors ligne du code) ; code de vérification à 6 chiffres tiré de la poignée de main et de deux aléas engagés avant
  d'être révélés, confirmé des deux côtés (un intermédiaire, même avec le code d'invitation, donne
  deux codes différents sauf une chance sur un million). Le code QR porte aussi l'empreinte de la
  clé de l'appareil qui invite.
- Écoute : adresses Tailscale (100.64/10), sinon l'adresse privée du réseau local ; jamais publique.
  Démarrée seulement quand un appareil est lié ou qu'une invitation est ouverte.
- Notifications partagées (étape 2) : titre et texte masqués (`souvenirs::masquer`) et coupés
  avant le départ ; l'appareil qui reçoit n'en fait qu'une bulle, sans lien ni action (un lien
  `majsys:` ou `maj:` d'un autre appareil n'est jamais transmis). Comptes mail et agendas ne voyagent
  que sous forme d'empreinte (Blake2s), pour éviter les doublons. Rien n'est gardé sur disque : la
  file d'attente (une heure au plus) est en mémoire.
- Copie des clés (étape 3) : l'offre ne porte que des noms ; l'appareil cible la montre et attend
  l'accord de la personne devant lui (2 minutes, une offre à la fois) ; il ne range QUE les éléments
  montrés et acceptés (un élément glissé ensuite est ignoré), et seulement des fournisseurs connus
  et des clés plausibles. Les valeurs vont droit au trousseau (secret-tool, par l'entrée standard),
  jamais sur disque ni au journal. La cible doit se déclarer ordinateur, sinon rien ne part (l'app
  Android ne le fera jamais). La source note les noms copiés vers chaque appareil, pour dire quoi
  changer s'il est retiré.
- Questions au maki d'un autre appareil (étape 4) : l'appareil qui répond fait tourner son propre
  cerveau, avec ses règles strictes (src/regles.rs) ; chaque `Host::confirm` part au demandeur
  (5 minutes pour répondre, sinon non ; demandeur parti : plus rien n'est accordé). Outils retirés à
  distance (`brain::HORS_DISTANCE`) : clavier, fenêtres, bureaux, presse-papiers, capture et lecture
  d'écran, terminal de la bulle et mise à jour du système (sudo) ; un appel quand même est refusé à
  l'exécution. Étapes, questions d'accord et réponse sont masquées (`souvenirs::masquer`) ; le texte
  en cours ne part pas. L'historique reçu est vérifié (rôles `user`/`assistant`, 16 au plus, textes
  bornés). Une question d'ailleurs à la fois ; une bulle la signale sur l'écran qui répond ;
  `[liaison] demandes = false` les refuse toutes. Le journal ne note que « question de X ».
- Terminal partagé (étape 4b) : `[liaison] terminal` (oui par défaut) le permet. Seul un dossier de
  commande sous `console/` d'ici (nom alphanumérique, jamais un terminal lui-même recopié) est servi ;
  les touches (4 Kio au plus par tour) ne vont qu'à une commande vivante. Le mot de passe de sudo se
  tape chez le demandeur : il ne fait que passer (canal chiffré, puis le tube de la commande ;
  `script` ne l'écrit pas car l'écho est coupé), n'est gardé ni au journal ni au miroir. Le miroir
  ne devient jamais la commande « courante » d'ici : les outils du modèle d'ici ne la lisent ni n'y
  écrivent. Sans partage, les outils du terminal (`brain::OUTILS_TERMINAL`) sont retirés aux
  questions venues d'ailleurs. Une bulle signale sur l'écran qui répond qui suit le terminal.
- Les étapes suivantes (tablette) ne passent QUE par ce canal ; la tablette ne
  recevra jamais de clé ni de mot de passe.

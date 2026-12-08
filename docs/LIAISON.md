# Liaison entre appareils — conception (2026-11-30)

Demande d'Antsa : relier ses ordinateurs et sa tablette « de façon très sécurisée », pour avoir
partout, en temps réel, les notifications et les outils ; partager les clés d'API et les comptes
mail ; une version tablette légère.

Choix d'Antsa :
- **Transport** : Tailscale, plus un chiffrement de bout en bout propre à L Katta (aucun serveur
  tiers). Pour les autres utilisateurs, sans Tailscale : la même chose sur le réseau local.
- **Partagé** : clés d'API, comptes mail, notifications en direct, outils à distance.
- **Tablette** : une app Android légère (Rust egui, comme Fanoratana), qui ne fait pas tourner de
  modèle elle-même.

Étapes 1 (2026-12-01), 2 (2026-12-02), 3 (2026-12-04) et 4 (2026-12-06 : parler au maki d'un autre appareil, terminal partagé) faites, src/liaison.rs ; l'app Android reste à faire. Conception de l'app Android (étape 5) : docs/ANDROID.md (2026-12-08). Tout doit marcher pour n'importe quel utilisateur, pas seulement chez Antsa.

## Principes de sécurité

1. **Rien sans appairage.** Un appareil n'accepte que les appareils appairés, reconnus par leur
   clé publique. L'adresse (IP Tailscale ou locale) ne vaut pas preuve.
2. **Double chiffrement.** Tailscale (WireGuard) chiffre déjà ; L Katta ajoute un canal **Noise**
   (`Noise_XXpsk0_25519_ChaChaPoly_BLAKE2s`, crate `snow`, hybride post-quantique : voir plus bas) avec authentification mutuelle et secret
   persistant (*forward secrecy*). Un réseau Tailscale compromis ou un réseau local sans Tailscale
   ne voit rien.
3. **Clés privées au trousseau.** L'identité de chaque appareil (paire X25519 pour Noise, et la clé du
   coffre qui masque les secrets de paire) vit dans le trousseau du bureau (Secret Service), ou dans l'Android Keystore pour
   la tablette. Jamais dans un fichier de L Katta.
4. **Appairage vérifié à l'œil.** Sur le premier appareil : « Lier un appareil » montre un code QR
   et un code de 8 caractères, valables 5 minutes et une seule fois (adresse, empreinte de la clé,
   secret d'appairage). Le nouvel appareil le scanne ou le tape. Les deux échangent leurs clés
   publiques dans un canal protégé par ce secret. Le code n'est jamais utilisé comme clé : il entre dans
   **SPAKE2** (RFC 9382), un échange authentifié par mot de passe dont la clé devient le `psk3`
   de Noise (`XXpsk0+psk3`). Qui intercepte la connexion ne peut pas chercher le code hors
   ligne : il n'a qu'un essai, et l'invitation est consommée. Puis **les deux écrans
   affichent le même code de vérification à 6 chiffres** : Antsa confirme des deux côtés. Ce code
   dépend de la poignée de main et de deux aléas : chaque appareil s'engage d'abord sur le sien
   (son condensé) et ne le révèle qu'après avoir reçu l'engagement de l'autre. Un intermédiaire,
   même s'il connaît le code d'invitation, ne peut donc pas essayer des clés jusqu'à obtenir le
   même code des deux côtés : il n'a qu'une chance sur un million.
5. **Les secrets ne voyagent que sur demande, et seulement entre ordinateurs.** « Copier mes clés
   vers le Dell » : liste des clés et comptes choisis, accord sur l'appareil source **et** sur
   l'appareil cible, envoi dans le canal Noise, rangement direct au trousseau de la cible, rien
   sur disque. **La tablette ne reçoit jamais de clé ni de mot de passe** : elle demande au maki
   d'un ordinateur, qui garde ses secrets.
6. **Toute action est confirmée sur l'appareil qui la demande**, comme dans la bulle aujourd'hui
   (« Lancer la mise à jour ? Oui / Non »). Les règles strictes (src/regles.rs) et `Host::confirm`
   restent appliquées par l'ordinateur qui exécute. Jamais de sudo à distance sans terminal visible
   chez Antsa (le mot de passe se tape sur l'appareil qui le demande, chiffré, jamais gardé).
7. **Révocation.** Réglages → Appareils liés : nom, dernière connexion, « Retirer ». Un appareil
   retiré est refusé aussitôt ; s'il avait reçu des clés, L Katta propose de les changer (lien
   vers la page du fournisseur).
8. **Écoute minimale.** Le service n'écoute que sur l'adresse Tailscale (100.x / fd7a:…) si elle
   existe, sinon sur le réseau local, jamais sur une adresse publique ; coupé par défaut, allumé
   par l'appairage. Journal des connexions consultable (256 Kio au plus). Toute la poignée de
   main doit finir en 20 secondes.
9. **Traces.** Ce qui passe (notifications, échanges) suit les mêmes règles que le journal local :
   secrets masqués (`souvenirs::masquer`), rien d'autre gardé.

## Échange hybride post-quantique

Menace visée : quelqu'un enregistre aujourd'hui ce qui passe sur le réseau et le déchiffre le jour
où un ordinateur quantique casse X25519. Réponse : l'échange de clés combine X25519 et
**ML-KEM-768** (FIPS 203, crate `ml-kem`, Rust pur) ; il faut casser les deux.

1. Après l'octet de mode, celui qui appelle envoie une clé d'encapsulation ML-KEM neuve
   (1184 octets, jetée après la connexion) ; l'autre répond par le chiffré (1088 octets).
2. Le secret de 32 octets entre dans Noise comme clé pré-partagée dès le premier message
   (`psk0`) : canal `XXpsk0`, appairage `XXpsk0+psk3` (le code d'invitation reste en `psk3`).
3. Le prologue Noise est `lkatta-liaison-v2` suivi du condensé BLAKE2s de la clé et du chiffré :
   toute modification en route fait échouer la poignée de main, avant tout message.
4. Pas de repli : un appareil qui n'envoie pas cet échange est refusé.

Le chiffrement des messages (ChaCha20-Poly1305, clé de 256 bits) résiste déjà.

**Identité : le secret de paire.** Une clé X25519 seule pourrait être imitée par qui aurait un
ordinateur quantique au moment de la connexion. Chaque paire d'appareils partage donc un secret
de 32 octets :

1. À l'appairage, dans le canal déjà chiffré (hybride, protégé par le code d'invitation et le code
   de vérification), chacun envoie 32 octets tirés au hasard. Le secret est le condensé BLAKE2s
   des deux aléas et de l'empreinte de la poignée de main.
2. À chaque connexion, après l'échange ML-KEM, celui qui appelle envoie une étiquette : le
   condensé du secret de paire et de l'échange en cours. Elle change à chaque fois et ne dit
   rien à qui écoute ; celui qui répond retrouve ainsi la paire, ou refuse.
3. La clé pré-partagée de Noise (`psk0`) est le condensé du secret ML-KEM et du secret de paire.
   Sans lui, la poignée de main échoue, même avec la bonne clé X25519. La clé X25519 est
   toujours vérifiée ensuite.
4. Dans `appareils.json`, le secret est écrit masqué par une clé aléatoire, le coffre, gardée
   au trousseau avec la clé privée et sans lien avec X25519 : retrouver la clé privée d'après
   la clé publique ne donne pas les secrets. Chaque entrée a son aléa et un sceau ; une entrée
   altérée ou recopiée est rejetée.

Un appareil lié avant ce secret est à retirer puis à relier. Aucun algorithme n'est écrit ici :
seulement l'assemblage de primitives normalisées (X25519, ML-KEM, BLAKE2s, ChaCha20-Poly1305).

## Ce qui passe sur le canal

Messages courts (JSON dans les trames Noise), dans les deux sens :
- `notifs` : liste de notifications (genre `rappel`, `mail` ou `systeme`, titre, texte masqué,
  empreintes des sources, heure) ; réponse `ok`. Rappels et rendez-vous, nouveaux mails, fin de
  mise à jour du système, alertes de santé et de sauvegarde. Chaque appareil choisit ce qu'il
  affiche (réglages `[liaison]`) ; les réponses du maki viendront avec l'étape 4.
- `demande` (16 derniers échanges en texte, côté, mode) → `etape` (moteur, outil) et `accord?`
  (question ; réponse `accord` avec `oui`) autant qu'il faut → `reponse` ou `erreur` ; ou tout de
  suite `refus` (réglage `[liaison] demandes` coupé) / `occupe` (une question d'ailleurs à la
  fois). Le texte en cours n'est pas envoyé : seule la réponse finie part, secrets masqués.
- `terminal` (`id` du dossier de la commande, `lu` : octets déjà reçus, `touches` en base64) →
  `terminal` (suite du journal en base64, `lu`, `vivante`, `code`, `mdp`) ou `refus` / `aucun`.
  Le demandeur interroge toutes les 120 à 500 ms et recopie dans un dossier « miroir »
  (`console/distant-…`, fichier `distant`) que la bulle affiche comme un terminal d'ici ; ce qu'on
  y tape passe par son tube vers celui de la commande là-bas.
- `copie?` (noms seulement) → `accord` (`ordinateur: true`) ou `refus` / `occupe` → `copie`
  (valeurs) → `rangees` : seulement pour la copie de clés entre ordinateurs (point 5).
- `presence` : en ligne, occupé (visio, Ne pas déranger).

## Étapes proposées

1. **Identité, appairage, canal** (ordinateur ↔ ordinateur) : clés au trousseau, code QR et code
   texte, code de vérification, Noise, liste des appareils et révocation, écoute sur Tailscale.
2. **Notifications en direct** entre ordinateurs (bulles du maki sur l'autre écran).
3. **Copie des clés et des comptes mail** entre ordinateurs (accord des deux côtés).
4. **Outils à distance** : parler au maki d'un autre appareil, accords renvoyés au demandeur,
   terminal de la bulle partagé.
5. **App Android légère** : coquille Kotlin + Rust egui (montage Fanoratana), appairage par QR,
   discussion avec le maki d'un ordinateur, notifications Android (service au premier plan
   discret quand le canal est ouvert, sinon relève périodique), terminal suivi à distance.
   Préalable : le protocole partagé, crate `lkatta-liaison` (fait, docs/ANDROID.md).

## Crates à ajouter (avec accord, au moment venu)

`snow` (Noise), `x25519-dalek` ou les clés de `snow`, `qrcode` (affichage du code), `rand_core`.
`ed25519-compact` est déjà là.

## Points ouverts

- Batterie de la tablette : connexion permanente (service au premier plan) ou relève toutes les
  15 min. Proposé : permanente seulement sur secteur ou Wi-Fi, réglable.
- Ordinateur éteint ou en veille : la tablette affiche « hors ligne » ; pas de relais (choix
  d'Antsa : aucun serveur tiers).

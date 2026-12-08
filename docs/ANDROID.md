# L Katta sur Android — conception (2026-12-08)

Remplace la réflexion du 2026-11-09, écrite avant la liaison. Choix déjà faits par Antsa
(docs/LIAISON.md) : app Android légère en Rust egui, montée comme Fanoratana ; elle **ne fait
pas tourner de modèle** ; elle **ne reçoit jamais de clé ni de mot de passe**. Étape 5 de la
liaison (docs/TODO.md).

## Ce que fait l'app : la télécommande des ordinateurs

La tablette (ou le téléphone) n'est pas un second maki. Elle parle aux makis des ordinateurs
liés, qui gardent les modèles, les fichiers, les clés et les outils.

| Écran | Ce qu'il fait | Message de la liaison |
|---|---|---|
| Appareils | Ordinateurs liés, en ligne ou non (« ping » toutes les 30 s quand l'app est ouverte), « Retirer » | `ping` / `pong` |
| Lier | Scanner le QR montré par l'ordinateur (ou taper l'adresse et le code), puis comparer les 6 chiffres | appairage SPAKE2 + Noise + ML-KEM, inchangé |
| Discussion | Parler au maki d'un ordinateur choisi ; ses étapes (« il cherche… ») ; ses demandes d'accord en **Oui / Non** sur la tablette | `demande`, `etape`, `accord`, `reponse` |
| Terminal | Suivre le terminal de la bulle de l'ordinateur, répondre (« [O/n] », Ctrl+C), taper le mot de passe de sudo dans un champ à points | `terminal` |
| Notifications | Rappels, rendez-vous, mails, pannes, fin de mise à jour des ordinateurs, en **notifications Android** | `abonner` (nouveau, plus bas) |

Pas dans l'app : copie des clés (refusée des deux côtés, plus bas), modèle local, lecture de
l'écran, presse-papiers, accès aux fichiers de la tablette. Pour les autres utilisateurs, sans
Tailscale : la même chose sur le réseau local de la maison.

## Sécurité (en plus des principes de docs/LIAISON.md)

1. **Même protocole, même code.** La tablette utilise exactement le code de l'ordinateur pour
   l'appairage et le canal (crate partagé, plus bas) : aucune seconde implémentation, aucun
   repli. Un ordinateur resté à une version sans ML-KEM est refusé, comme aujourd'hui.
2. **Identité de la tablette.** La clé privée X25519 et la clé du coffre sont chiffrées
   (AES-256-GCM) par une clé de l'**Android Keystore** (matérielle si possible, jamais
   exportable) et rangées dans le stockage privé de l'app. Sans le Keystore de cette tablette,
   le fichier ne donne rien. Sauvegarde Android **coupée** pour ces fichiers
   (`dataExtractionRules`) : une sauvegarde restaurée ailleurs ne doit pas pouvoir se faire
   passer pour la tablette.
3. **Genre à l'appairage.** Chaque appareil annonce son genre (`ordinateur`, `tablette`,
   `telephone`) pendant l'appairage ; il est gardé dans `appareils.json`. Un ordinateur ne
   **propose** jamais de copie vers une tablette (bouton absent), et la tablette répond `refus`
   à toute `copie?` (double garde ; aujourd'hui seule la réponse `ordinateur: true` protège).
4. **La tablette n'écoute pas.** Aucun port ouvert sur la tablette : c'est toujours elle qui
   appelle. Les notifications arrivent sur un canal qu'elle a ouvert (`abonner`).
5. **Mot de passe de sudo.** Tapé dans un champ à points, envoyé chiffré, effacé de la mémoire
   aussitôt (`Zeroizing`), jamais écrit, jamais dans le presse-papiers (champ marqué sensible :
   pas de clavier qui apprend, pas de capture d'écran de cet écran : `FLAG_SECURE`).
6. **Accords.** Une action demandée depuis la tablette est acceptée **sur la tablette**
   (Oui / Non), comme depuis un autre ordinateur ; les règles strictes restent appliquées par
   l'ordinateur qui exécute.
7. **Tablette perdue.** « Retirer » sur un ordinateur la coupe aussitôt (canaux ouverts
   compris) ; comme elle n'a reçu aucune clé, rien d'autre à changer.

## Nouveau dans le protocole : `abonner`

La tablette ouvre un canal et envoie `{"type": "abonner", "depuis": <quand>}`. L'ordinateur
répond d'abord avec la file de l'heure passée (celle qui existe déjà pour un appareil éteint),
puis garde le canal et y pousse chaque nouvelle notification (`{"type": "notifs", ...}`). Un
`ping` toutes les 60 s garde le canal ; s'il tombe, la tablette rappelle (attente croissante,
1 min au plus). Les filtres `[liaison]` de l'ordinateur s'appliquent comme pour un ordinateur.

Côté batterie (point ouvert de LIAISON.md, tranché ainsi) :
- app ouverte : canal permanent ;
- app fermée, **sur secteur ou en Wi-Fi** : service au premier plan discret
  (« L Katta écoute tes ordinateurs », réglable, coupé par défaut) ;
- sinon : relève par WorkManager toutes les 15 min (`abonner` puis fermeture).

## Architecture

```
L-Katta/
  Cargo.toml              espace de travail : members = [".", "crates/*"], exclut l'app Android
  src/                    le maki de bureau, inchangé pour l'utilisateur
  crates/lkatta-liaison/  le protocole seul (nouveau)
  apps/lkatta-android/    cdylib egui (cargo-ndk), construit à part
  android/                coquille Gradle (copiée de Fanoratana, id io.github.raantss18.lkatta)
```

**`lkatta-liaison`** ne dépend ni de Wayland, ni du trousseau, ni du moteur :
- trames, échéance de la poignée de main (20 s), `lire_tout` ;
- appairage : SPAKE2, Noise `XXpsk0+psk3`, ML-KEM-768, engagements, code à 6 chiffres ;
- canal : Noise `XXpsk0` + ML-KEM, secret de paire, `Canal` sur **tout flux `Read + Write`**
  (TCP aujourd'hui ; testable en mémoire) ;
- types : `Appareil` (avec `genre`), `Notif`, invitation et QR (`lire_qr`, `qr_texte`) ;
- un trait `Coffre` pour l'identité (lire / écrire la clé privée et la clé du coffre) : le
  bureau le remplit avec le Secret Service, Android avec le Keystore ;
- dépendances : `snow`, `ml-kem`, `spake2`, `blake2`, `zeroize`, `curve25519-dalek`, `serde`.

`src/liaison.rs` garde ce qui est propre au bureau (écoute, notifications des sources,
demandes au cerveau, terminal de la console, copie au trousseau, CLI) et appelle le crate. Les
tests de la liaison passent dans le crate ; ceux du bureau ne changent pas.

**Coquille Android** (comme Fanoratana) : `GameActivity` + egui (wgpu) ; petites classes Java
appelées par JNI pour ce qu'egui ne fait pas : Keystore, scan du QR (CameraX + ML Kit, déjà
utilisé dans Fanoratana, ou saisie à la main si refusé), notifications Android, service au
premier plan, WorkManager, `FLAG_SECURE`. Le maki dessiné (`mascot/dessin.rs`) viendra plus
tard dans un crate à lui ; la 0.1 se contente d'une icône.

## Étapes

- **5a. Le crate `lkatta-liaison`** : sortir le protocole, `Canal` générique, trait `Coffre`,
  `genre` à l'appairage (un appareil lié avant reste « ordinateur »). Bureau inchangé, tous les
  tests verts, essai réel entre ce PC et le Dell. *(une session)*
- **5b. `abonner`** côté ordinateur, essayé avec un petit client de test en ligne de commande
  (`lkatta liaison abonner dell`). *(une demi-session)*
- **5c. La coquille et l'appairage** : APK qui se lie à un ordinateur (code tapé, puis QR),
  identité au Keystore, écran Appareils. Essai sur l'émulateur, puis sur la tablette. *(une à
  deux sessions)*
- **5d. Discussion et accords** depuis la tablette. *(une session)*
- **5e. Notifications Android** (canal, service, relève). *(une session)*
- **5f. Terminal suivi** et mot de passe de sudo. *(une session)*
- **5g. Publication** : APK signé (clé à part, sur le NAS comme les autres), joint à la version
  GitHub, page du site ; mise à jour dans l'app vérifiée par la même signature Ed25519.

## Essais

- Émulateur : un AVD à lui, `lkatta_tab` (image android-36 déjà installée), jamais ceux des
  autres projets.
- Tablette : à la fin de chaque étape visible, sur la tablette qu'Antsa choisira.
- Réseau : l'émulateur arrive sur l'ordinateur par 10.0.2.2, c'est-à-dire sur 127.0.0.1, où
  le maki n'écoute pas. Pour les essais seulement, un maki d'essai (dossiers XDG à part,
  jamais celui d'Antsa) écoute aussi sur 127.0.0.1 avec `LKATTA_LIAISON_LOCAL=1`. La tablette
  passe par Tailscale.

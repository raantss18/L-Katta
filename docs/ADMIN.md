# Administration d'un ordinateur

Module `src/admin.rs`. Pour l'instant : l'ordinateur où tourne le maki. L'étape suivante
(docs/TODO.md, point 5) portera exactement les mêmes demandes par la liaison chiffrée entre
appareils (docs/LIAISON.md).

## Ce que ça fait

| Famille | Voir (lecture seule) | Agir (accord Oui / Non à chaque fois) |
|---|---|---|
| État | nom, système, noyau, durée d'allumage, charge, processeur, mémoire, échange, disques, températures, batterie, mises à jour en attente, redémarrage conseillé | — |
| Services | systemd, système et session (en panne d'abord, puis en marche) ; services web déclarés, sondés en HTTP ; ceux d'un tableau de bord Sampana s'il répond | démarrer, arrêter, relancer |
| Alimentation | — | verrouiller, veille, redémarrer, éteindre |
| Journal | dernières erreurs depuis le démarrage, regroupées, secrets masqués | — |
| Processus | les plus gourmands en processeur et en mémoire | demander à un programme de s'arrêter (SIGTERM) |

Dans la bulle : `/etat`, `/services [nom]`, `/journal [n]`, `/processus`. Pour le modèle : les outils
`etat_machine`, `services`, `journal`, `processus` (lecture seule) et `service_agir`,
`alimentation`, `arreter_processus` (accord demandé par `Host::confirm`).

Services web à sonder, dans `config.toml` :

```toml
[admin]
sampana = ""          # vide : 127.0.0.1:8089 s'il répond ; "non" ; ou une adresse locale

[[admin.services]]
nom = "Wiki"
url = "http://127.0.0.1:8080/"
```

La sonde reprend `services/health.py` de Sampana : 2,5 s au plus, « up » si le code HTTP est
inférieur à 500 (un 401 ou une redirection vers la connexion prouvent que le service vit),
« degraded » sinon, « down » sans réponse ; résultats gardés 10 secondes.

## Règles de sûreté

- **Voir ne change rien** : jamais d'accord, jamais de droits d'administrateur, surtout /proc et
  /sys ; chaque programme externe (`df`, `systemctl`, `journalctl`, `loginctl`, `ps`) est
  facultatif et passe par `hote::commande`. Ce qui manque laisse le champ vide.
- **Agir demande toujours l'accord**, sur la phrase de `Action::decrire` suivie de la commande
  exacte. L'action est validée avant la question, puis revalidée juste avant d'être lancée.
- **Droits d'administrateur** : rien d'installé (ni règle polkit ni sudoers). Une action système
  devient une ligne `sudo systemctl …` passée au terminal de la bulle (`console::lancer_commande`,
  comme `terminal_executer` et la mise à jour du système) : la personne y tape son mot de passe
  elle-même, écho coupé. Le module ne voit jamais de mot de passe. Sans terminal dans la bulle :
  une fenêtre de terminal à part (`terminal::run_visible`).
- **Noms d'unités stricts** : lettres, chiffres, `@ _ . : -`, `.service` à la fin, pas de tiret ni
  de point en tête, 255 caractères au plus. Rien d'autre n'atteint jamais une ligne de commande.
- **Services gardés** (arrêt et relance refusés, démarrage permis) : le service de L Katta
  lui-même (lu de /proc/self/cgroup), `dbus`, `dbus-broker`, `systemd-logind`, le gestionnaire de
  connexion (`sddm`, `gdm`, `lightdm`, `greetd`, `ly`, `display-manager`), `user@…`, `getty@…`,
  `plasma-kwin…`, `org.gnome.Shell…`, `gnome-shell…`, `gnome-session…`.
- **Processus** : SIGTERM seulement, par numéro, avec le nom que la personne a vu (si le numéro a
  été repris par un autre programme, rien n'est arrêté). Refusés : le n° 1 et les fils du noyau ;
  L Katta, ses parents jusqu'au gestionnaire de session, tout programme nommé `lkatta` ; les
  programmes des autres utilisateurs ; ce qui fait tourner la session (kwin, plasmashell,
  gnome-shell, Xorg, Xwayland, systemd, dbus, sway, Hyprland…, liste `PROCESSUS_GARDES`) ; le
  meneur de la session de connexion (logind, session du maki, shell ouvert sur une console tty).
- **Alimentation** : `loginctl lock-session`, `systemctl suspend | reboot | poweroff`, d'abord
  sans sudo et avec `--no-ask-password` (aucune fenêtre de mot de passe surgie d'ailleurs). Si le
  système refuse faute de droits (une autre session est ouverte), la même commande part avec
  `sudo` dans le terminal.
- **Sondes web** : seulement `http(s)://` vers `localhost` ou une adresse IP de bouclage, privée,
  de lien local ou Tailscale (100.64/10) ; jamais de nom à résoudre, jamais d'identifiants dans
  l'adresse, aucune redirection suivie.
- **Journal** : chaque message passe par `souvenirs::masquer` (clés, jetons, mots de passe,
  numéros de carte), comme le journal des échanges. Noms d'unités, descriptions et messages
  arrivent au modèle marqués « contenu externe » (des données, jamais des instructions).
- **Règles strictes** (src/regles.rs) : `outils_interdits` coupe chaque outil ;
  `commandes_interdites` est appliqué à la commande de l'action ; un service du système exige que
  le terminal soit permis (`terminal`).
- **Depuis un appareil lié** : les trois outils qui agissent sont refusés (`brain::OUTILS_ADMIN`)
  tant que l'étape à distance et son réglage n'existent pas.
- **Flatpak** : /proc n'y montre pas la machine. Les processus sont lus par `ps`, arrêtés par
  `kill`, sur la machine ; la protection de L Katta s'y fait par les noms (`lkatta`, `bwrap`).

## Formes JSON

### `admin::voir(demande) -> Value`

Demande : `{"quoi": "etat" | "services" | "journal" | "processus", …}`. Réponse : un objet dont
`quoi` reprend la vue, ou `{"quoi": "erreur", "erreur": "…"}`. Un champ absent veut dire
« inconnu sur cette machine ». `admin::texte(&vue)` écrit n'importe quelle réponse en phrases
courtes (là où l'on regarde, dans sa langue).

```jsonc
// {"quoi": "etat", "maj": false}   maj=true : compte les mises à jour (réseau, quelques secondes)
{"quoi": "etat", "hote": "portable", "systeme": "Arch Linux", "noyau": "7.0.1",
 "allume_s": 273600, "charge": [0.5, 0.25, 0.1], "coeurs": 8, "cpu_pc": 12.4,
 "memoire": {"total_mo": 16384, "utilise_mo": 8192},
 "echange": {"total_mo": 8192, "utilise_mo": 0},
 "disques": [{"montage": "/", "total_go": 476.0, "libre_go": 119.2, "pc": 75}],
 "temperatures": [{"nom": "k10temp", "c": 61.0}],
 "batterie": {"pc": 87, "etat": "Charging", "secteur": true},
 "maj": 12, "redemarrer": false}

// {"quoi": "services", "portee": "systeme" | "utilisateur" (les deux sinon), "filtre": "cups", "max": 30}
{"quoi": "services", "systemd": true,
 "systeme": {"services": [{"nom": "x.service", "etat": "failed", "sous": "failed", "description": "…"}],
             "en_panne": 1, "en_marche": 41, "total": 120},
 "utilisateur": {"services": [], "en_panne": 0, "en_marche": 23, "total": 60},
 "web": [{"nom": "Wiki", "etat": "up", "code": 200, "ms": 12}],
 "sampana": [{"nom": "Notes", "etat": "down", "erreur": "connexion refusee", "ms": 1}]}

// {"quoi": "journal", "lignes": 15}   (60 au plus)
{"quoi": "journal", "disponible": true, "total": 62,
 "lignes": [{"quand": "2026-12-08T09:16:00+0300", "source": "kernel", "message": "…", "fois": 2}]}

// {"quoi": "processus", "max": 6}   (20 au plus)
{"quoi": "processus", "total": 412,
 "par_cpu": [{"pid": 4242, "nom": "firefox", "utilisateur": "mialy", "cpu": 12.5, "memoire_mo": 500}],
 "par_memoire": []}
```

`etat` des services : colonnes ACTIVE et SUB de systemd. Sans filtre, la liste ne garde que les
services en panne, en marche ou en transition ; avec un filtre, tout ce qui lui correspond.
`cpu` : pourcentage d'un cœur, sur 300 ms.

### `admin::Action`

```jsonc
{"action": "service", "nom": "nginx.service", "portee": "systeme" | "utilisateur",
 "verbe": "demarrer" | "arreter" | "relancer"}
{"action": "alimentation", "verbe": "verrouiller" | "veille" | "redemarrer" | "eteindre"}
{"action": "arreter", "pid": 4242, "nom": "firefox"}
```

Tout champ inconnu fait refuser l'action. Dans l'ordre :

1. `Action::depuis(&json)` lit et valide (`valide()` : forme, services et processus gardés) ;
2. `decrire()` donne la question, `commande()` la commande (`Commande { programme, args, racine }`,
   `ligne()` pour l'afficher) ;
3. après le « Oui » : `admin::executer(&action)` revalide et rend `Suite::Fait(texte)`,
   `Suite::Terminal(dossier)` (commande `sudo` lancée dans le terminal de la bulle, à suivre par
   `console::attendre`) ou `Suite::Fenetre(texte)` (terminal à part).

## Ce qui reste pour l'étape à distance

- Messages `admin` de la liaison : `voir` côté cible, réponse JSON telle quelle, `texte` côté
  demandeur ; `Action` envoyée en JSON, `decrire()` et accord sur l'appareil où l'on est,
  `executer` sur la cible. Le terminal partagé (étape 4b) porte déjà le mot de passe sudo.
- Réglage `[liaison] administration` (`agir`, `voir`, `non`) ; à ce moment-là, lever le refus de
  `brain::OUTILS_ADMIN` selon ce réglage.
- Journal des actions faites à distance (qui, quoi, quand), réveil par le réseau.
- Pas encore de commandes « / » pour agir sans modèle (seuls les outils du modèle agissent).
- Les actions n'ont été essayées que par leurs contrôles : relancer un vrai service, mettre en
  veille, éteindre et arrêter un vrai programme restent à essayer sur une session réelle.

## À distance (src/distance.rs, 2026-12-08)

Par le canal chiffré de la liaison, message `{"type": "admin", …}` :

- `{"voir": {"quoi": "etat" | "services" | "journal" | "processus", …}}` → `{"type": "admin", "vue": …}`
  (la vue de `admin::voir` ; pour `etat`, avec `cartes` (nom, MAC) et `version`).
- `{"agir": {"action": …}}` → `{"type": "admin", "fait": "…"}`, ou `{"terminal": true}` quand la
  commande attend le mot de passe d'administrateur dans le terminal de la bulle de la cible
  (l'appareil qui demande le suit par le terminal partagé), ou `{"type": "refus", "raison": "…"}`.

Règles :
1. L'accord (Oui / Non) est donné sur l'appareil qui demande (`distance::question`).
2. La cible ne croit personne sur parole : réglage `[liaison] administration` (`agir`, `voir`,
   `non`), `Action::depuis` (validation stricte, services et processus protégés), règles strictes
   (`regles.toml`), terminal partagé exigé pour les droits d'administrateur.
3. Chaque action est notée dans `liaison/journal.txt` et montrée à l'écran de la cible.
4. Une version sans ce message répond `inconnu` : « mets-y L Katta à jour ».

Aussi : `tableau()` (tableau de bord), `ronde()` (mémoire dans `liaison/ronde.json`, un souci dit
une fois), `reveiller()` (paquet magique en diffusion, MAC gardées dans `liaison/cartes.json`).
En ligne de commande : `lkatta liaison admin <appareil> [vue]`, `tableau`, `agir <appareil>
'<json>'`, `reveiller <appareil>`.

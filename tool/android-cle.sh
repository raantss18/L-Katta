#!/usr/bin/env bash
# Crée la clé de publication de l'app Android (docs/ANDROID.md, étape 6j), une seule fois.
#
#   release-keys/lkatta-android.p12   magasin PKCS12, alias « lkatta » (hors Git)
#   release-keys/android.properties   son mot de passe (hors Git, 600), pour la copie de secours
#   trousseau : lkatta=cle-android     le même mot de passe, lu par tool/android-apk.sh
#
# Le mot de passe est tiré au hasard et n'est jamais affiché. Garde une copie de ces deux
# fichiers hors de l'ordinateur : sans eux, plus aucune mise à jour de l'app ne s'installe
# par-dessus (Android refuse un APK signé par une autre clé).
set -euo pipefail
cd "$(dirname "$0")/.."
ks="release-keys/lkatta-android.p12"
props="release-keys/android.properties"
[ -e "$ks" ] && { echo "la clé existe déjà : $ks" >&2; exit 1; }
mkdir -p release-keys
umask 077
LKATTA_KS_MDP="$(head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 32)"
export LKATTA_KS_MDP
keytool -genkeypair -keystore "$ks" -storetype PKCS12 -alias lkatta -keyalg RSA -keysize 4096 \
    -validity 12000 -dname "CN=L Katta, O=raantss18" \
    -storepass:env LKATTA_KS_MDP -keypass:env LKATTA_KS_MDP >/dev/null 2>&1
printf 'storeFile=lkatta-android.p12\nkeyAlias=lkatta\nstorePassword=%s\n' "$LKATTA_KS_MDP" > "$props"
printf '%s' "$LKATTA_KS_MDP" | secret-tool store --label="L Katta : clé de l'app Android" lkatta cle-android
unset LKATTA_KS_MDP
echo "Clé créée : $ks (mot de passe au trousseau et dans $props)"

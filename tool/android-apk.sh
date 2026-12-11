#!/usr/bin/env bash
# Construit l'APK de L Katta pour Android (docs/ANDROID.md, étape 6b), sans Gradle : la
# bibliothèque Rust (apps/lkatta-android) pour arm64 et x86_64 (émulateur), la coquille Java
# (android/) par javac et d8, les ressources par aapt2, puis zipalign et apksigner.
#
# Il faut : la chaîne Rust de rustup avec les cibles Android, le NDK et les build-tools du SDK
# (Android Studio), un JDK 17. Signature : clé de publication (release-keys/lkatta-android.p12,
# hors Git, créée par tool/android-cle.sh ; mot de passe lu au trousseau, sinon dans
# release-keys/android.properties). Sans elle, ou avec LKATTA_APK_DEBUG=1 : clé de débogage
# d'Android (~/.android/debug.keystore), pour les essais seulement (jamais publiée).
# Version : celle de l'app, la même que celle de l'ordinateur (tool/version.py les avance ensemble).
#
# Usage : tool/android-apk.sh [cible…]   (défaut : aarch64-linux-android x86_64-linux-android)
# Sortie : target/android/apk/lkatta-android-<version>.apk (dernière ligne : son chemin)
set -euo pipefail
cd "$(dirname "$0")/.."
racine="$PWD"
cibles=("$@")
[ ${#cibles[@]} -gt 0 ] || cibles=(aarch64-linux-android x86_64-linux-android)

# Le premier SDK qui a un NDK et des build-tools (ANDROID_HOME peut désigner un SDK sans NDK).
sdk=""
for s in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$HOME/Android/Sdk"; do
    if [ -n "$s" ] && ls -d "$s"/ndk/* >/dev/null 2>&1 && [ -d "$s/build-tools" ]; then sdk="$s"; break; fi
done
ndk="${ANDROID_NDK_HOME:-$(ls -d "$sdk"/ndk/* 2>/dev/null | sort -V | tail -1)}"
outils="$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)"
plateforme="$(ls -d "$sdk"/platforms/android-* | sort -V | tail -1)"
jar="$plateforme/android.jar"
[ -d "$ndk" ] && [ -f "$jar" ] && [ -x "$outils/aapt2" ] || { echo "SDK ou NDK incomplet ($sdk)" >&2; exit 1; }
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$racine/target/android}"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' apps/lkatta-android/Cargo.toml | head -1)"
IFS=. read -r a b c <<<"$version"
code=$((a * 100 + b * 10 + c + 1))

travail="$CARGO_TARGET_DIR/apk/travail"
rm -rf "$travail"
mkdir -p "$travail"/{res/mipmap-xxxhdpi,classes,dex,apk}

# 1. Bibliothèque Rust, une par architecture.
for cible in "${cibles[@]}"; do
    case "$cible" in
        aarch64-linux-android) abi=arm64-v8a ;;
        x86_64-linux-android) abi=x86_64 ;;
        armv7-linux-androideabi) abi=armeabi-v7a ;;
        *) echo "cible inconnue : $cible" >&2; exit 1 ;;
    esac
    var="${cible//-/_}"
    clang="$bin/${cible/armv7-linux-androideabi/armv7a-linux-androideabi}26-clang"
    env "CC_$var=$clang" "AR_$var=$bin/llvm-ar" "CARGO_TARGET_${var^^}_LINKER=$clang" \
        cargo build -q -p lkatta-android --lib --release --target "$cible"
    mkdir -p "$travail/apk/lib/$abi"
    "$bin/llvm-strip" -o "$travail/apk/lib/$abi/liblkatta_android.so" "$CARGO_TARGET_DIR/$cible/release/liblkatta_android.so"
done

# 2. Icône : le maki dessiné par le bureau (`lkatta icone`), sans fichier à garder dans Git.
CARGO_TARGET_DIR="$racine/target" cargo run -q --bin lkatta -- icone "$travail/res/mipmap-xxxhdpi/icone.png" >/dev/null

# 3. Ressources et manifeste.
"$outils/aapt2" compile --dir "$travail/res" -o "$travail/res.zip"
"$outils/aapt2" link -I "$jar" --manifest android/AndroidManifest.xml "$travail/res.zip" \
    --min-sdk-version 26 --target-sdk-version 35 --version-code "$code" --version-name "$version" \
    -o "$travail/base.apk"

# 4. Coquille Java → dex.
javac -nowarn -Xlint:-options -source 1.8 -target 1.8 -bootclasspath "$jar" -d "$travail/classes" \
    $(find android/src -name '*.java')
"$outils/d8" --release --min-api 26 --lib "$jar" --output "$travail/dex" $(find "$travail/classes" -name '*.class')

# 5. Assemblage : dex compressé, bibliothèques non compressées (chargées en place).
cp "$travail/base.apk" "$travail/non-aligne.apk"
(cd "$travail/dex" && zip -q -X "$travail/non-aligne.apk" classes.dex)
(cd "$travail/apk" && zip -q -X -0 -r "$travail/non-aligne.apk" lib)
sortie="$CARGO_TARGET_DIR/apk/lkatta-android-$version.apk"
"$outils/zipalign" -f -P 16 4 "$travail/non-aligne.apk" "$travail/aligne.apk"
ks="$racine/release-keys/lkatta-android.p12"
if [ -f "$ks" ] && [ "${LKATTA_APK_DEBUG:-0}" != 1 ]; then
    LKATTA_KS_MDP="$(secret-tool lookup lkatta cle-android 2>/dev/null || true)"
    [ -n "$LKATTA_KS_MDP" ] || LKATTA_KS_MDP="$(sed -n 's/^storePassword=//p' "$racine/release-keys/android.properties" 2>/dev/null)"
    [ -n "$LKATTA_KS_MDP" ] || { echo "mot de passe de la clé Android introuvable (trousseau : lkatta=cle-android)" >&2; exit 1; }
    export LKATTA_KS_MDP
    "$outils/apksigner" sign --ks "$ks" --ks-type PKCS12 --ks-key-alias lkatta --ks-pass env:LKATTA_KS_MDP \
        --out "$sortie" "$travail/aligne.apk"
    unset LKATTA_KS_MDP
    echo "signé avec la clé de publication" >&2
else
    "$outils/apksigner" sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android --ks-key-alias androiddebugkey \
        --out "$sortie" "$travail/aligne.apk"
    echo "signé avec la clé de débogage (essais seulement)" >&2
fi
"$outils/apksigner" verify "$sortie"
du -h "$sortie" | cut -f1 >&2
echo "$sortie"

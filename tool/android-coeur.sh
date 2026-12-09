#!/usr/bin/env bash
# Vérifie que les crates partagés avec l'app Android (lkatta-coeur, lkatta-bulle, lkatta-liaison) se
# construisent pour Android (arm64 par défaut). Il faut la chaîne Rust de rustup (cible
# installée par `rustup target add aarch64-linux-android`) et le NDK d'Android Studio.
# Usage : tool/android-coeur.sh [cible] (aarch64-linux-android, x86_64-linux-android…)
set -euo pipefail
cible="${1:-aarch64-linux-android}"
ndk="${ANDROID_NDK_HOME:-$(ls -d "$HOME"/Android/Sdk/ndk/* 2>/dev/null | sort -V | tail -1)}"
[ -d "$ndk" ] || { echo "NDK introuvable : définir ANDROID_NDK_HOME" >&2; exit 1; }
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
clang="$bin/${cible/armv7-linux-androideabi/armv7a-linux-androideabi}26-clang"
var="${cible//-/_}"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/android}"
export "CC_$var=$clang" "AR_$var=$bin/llvm-ar"
export "CARGO_TARGET_${var^^}_LINKER=$clang"
cd "$(dirname "$0")/.."
cargo build -p lkatta-coeur -p lkatta-bulle -p lkatta-liaison --target "$cible"

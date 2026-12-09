//! Fonctions appelées par la coquille Java (classe `io.github.raantss18.lkatta.Natif`).
//! Toutes sont appelées depuis le fil de l'interface d'Android ; l'état vit dans `ETAT`.
//! Une panique ne traverse jamais la frontière : elle est notée dans `panique.txt`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Mutex;

use jni::JNIEnv;
use jni::objects::{JByteBuffer, JClass, JString};
use jni::sys::{jboolean, jfloat, jint, jstring};

use crate::ecran::Ecran;

static ETAT: Mutex<Option<Ecran>> = Mutex::new(None);

fn avec<R: Default>(f: impl FnOnce(&mut Ecran) -> R) -> R {
    catch_unwind(AssertUnwindSafe(|| {
        let mut g = ETAT.lock().unwrap_or_else(|e| e.into_inner());
        g.as_mut().map(f).unwrap_or_default()
    }))
    .unwrap_or_default()
}

fn chaine(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

/// Premier appel : dossier privé de l'app, langue d'Android (« fr », « en »…), taille de la
/// vue en pixels, densité, thème sombre.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_demarrer(
    mut env: JNIEnv,
    _: JClass,
    dossier: JString,
    langue: JString,
    largeur: jint,
    hauteur: jint,
    densite: jfloat,
    sombre: jboolean,
) {
    let dossier = PathBuf::from(chaine(&mut env, &dossier));
    let langue = chaine(&mut env, &langue);
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let journal = dossier.join("panique.txt");
        std::panic::set_hook(Box::new(move |i| {
            let _ = std::fs::write(&journal, format!("{i}\n{}", std::backtrace::Backtrace::force_capture()));
        }));
        let mut g = ETAT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = g.as_mut() {
            // L'activité est recréée (rotation, retour) : on garde la discussion.
            e.taille(largeur.max(1) as u32, hauteur.max(1) as u32, densite);
            e.theme(sombre != 0);
            return;
        }
        crate::demarrer(dossier, &langue);
        *g = Some(Ecran::new(lkatta_coeur::config::Config::load(), largeur.max(1) as u32, hauteur.max(1) as u32, densite, sombre != 0));
    }));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_taille(_: JNIEnv, _: JClass, largeur: jint, hauteur: jint, densite: jfloat) {
    avec(|e| e.taille(largeur.max(1) as u32, hauteur.max(1) as u32, densite));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_theme(_: JNIEnv, _: JClass, sombre: jboolean) {
    avec(|e| e.theme(sombre != 0));
}

/// Dessine dans un ByteBuffer direct de largeur × hauteur × 4 octets. Rend le délai avant
/// l'image suivante (ms ; 0 tout de suite ; −1 aucune).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_dessiner(env: JNIEnv, _: JClass, tampon: JByteBuffer) -> jint {
    let (Ok(p), Ok(n)) = (env.get_direct_buffer_address(&tampon), env.get_direct_buffer_capacity(&tampon)) else { return -1 };
    if p.is_null() {
        return -1;
    }
    // SAFETY : Java garde le tampon vivant pendant l'appel et n'y touche pas en même temps.
    let out = unsafe { std::slice::from_raw_parts_mut(p, n) };
    catch_unwind(AssertUnwindSafe(|| {
        let mut g = ETAT.lock().unwrap_or_else(|e| e.into_inner());
        g.as_mut().map(|e| e.dessiner(out)).unwrap_or(-1)
    }))
    .unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_toucher(_: JNIEnv, _: JClass, x: jfloat, y: jfloat) {
    avec(|e| e.toucher(x, y));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_glisser(_: JNIEnv, _: JClass, x: jfloat, y: jfloat, dy: jfloat) {
    avec(|e| e.glisser(x, y, dy));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_texte(mut env: JNIEnv, _: JClass, t: JString) {
    let t = chaine(&mut env, &t);
    avec(|e| e.texte(&t));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_effacer(_: JNIEnv, _: JClass, n: jint) {
    avec(|e| e.effacer(n.max(0) as usize));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_touche(_: JNIEnv, _: JClass, code: jint) -> jboolean {
    avec(|e| e.touche(code)) as jboolean
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_clavierFerme(_: JNIEnv, _: JClass) {
    avec(|e| e.clavier_ferme());
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_sauver(_: JNIEnv, _: JClass) {
    avec(|e| e.sauver());
}

/// Ce que Java doit faire (voir `sorties::encoder`).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_sorties(env: JNIEnv, _: JClass) -> jstring {
    let s = crate::sorties::encoder(&crate::sorties::prendre());
    env.new_string(s).map(|j| j.into_raw()).unwrap_or(std::ptr::null_mut())
}

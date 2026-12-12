//! Fonctions appelées par la coquille Java (classe `io.github.raantss18.lkatta.Natif`).
//! Toutes sont appelées depuis le fil de l'interface d'Android ; l'état vit dans `ETAT`.
//! Une panique ne traverse jamais la frontière : elle est notée dans `panique.txt`.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Mutex;

use jni::JNIEnv;
use jni::objects::{JByteArray, JByteBuffer, JClass, JString};
use jni::sys::{jboolean, jbyteArray, jfloat, jint, jstring};

use lkatta_bulle::vue::Vue;

use crate::ecran::{Disposition, Ecran};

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

/// Premier appel (idempotent) : dossier privé de l'app, langue d'Android (« fr », « en »…),
/// densité, thème sombre. La taille vient ensuite par `taille`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_initialiser(
    mut env: JNIEnv,
    _: JClass,
    dossier: JString,
    langue: JString,
    densite: jfloat,
    sombre: jboolean,
) {
    let dossier = PathBuf::from(chaine(&mut env, &dossier));
    let langue = chaine(&mut env, &langue);
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut g = ETAT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = g.as_mut() {
            // L'activité ou la bulle flottante revient : on garde la discussion.
            e.theme(sombre != 0);
            return;
        }
        let journal = dossier.join("panique.txt");
        std::panic::set_hook(Box::new(move |i| {
            let _ = std::fs::write(&journal, format!("{i}\n{}", std::backtrace::Backtrace::force_capture()));
        }));
        crate::demarrer(dossier, &langue);
        let mut e = Ecran::new(lkatta_coeur::config::Config::load(), 1, 1, densite, sombre != 0);
        e.taille(1, 1, densite);
        *g = Some(e);
    }));
}

/// Identité de liaison déchiffrée par le Keystore (64 octets, ou vide s'il n'y en a pas encore),
/// nom de l'appareil et genre. Java efface son tableau aussitôt après.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_identite(mut env: JNIEnv, _: JClass, brute: JByteArray, nom: JString, telephone: jboolean) {
    let b = if brute.is_null() { None } else { env.convert_byte_array(&brute).ok().map(zeroize::Zeroizing::new) };
    let nom = chaine(&mut env, &nom);
    let _ = catch_unwind(AssertUnwindSafe(|| crate::liaison::charger(b, &nom, telephone != 0)));
}

/// Identité neuve à chiffrer par le Keystore et à garder (null s'il n'y en a pas).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_identiteAGarder(env: JNIEnv, _: JClass) -> jbyteArray {
    match crate::liaison::a_garder() {
        Some(b) => env.byte_array_from_slice(&b).map(|a| a.into_raw()).unwrap_or(std::ptr::null_mut()),
        None => std::ptr::null_mut(),
    }
}

/// Langue de L Katta (« fr », « en ») : celle des réglages, sinon celle d'Android. Java s'en
/// sert pour ses propres textes (notification du maki flottant).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_langue(env: JNIEnv, _: JClass) -> jstring {
    env.new_string(lkatta_coeur::lang::code()).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// Le réglage « maki flottant » est-il allumé ?
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_flottant(_: JNIEnv, _: JClass) -> jboolean {
    avec(|e| e.discussion.cfg().android.flottant) as jboolean
}

/// Android permet-il la superposition (« afficher par-dessus les autres applis ») ?
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_superposition(_: JNIEnv, _: JClass, oui: jboolean) {
    avec(|e| e.discussion.regler_superposition(oui != 0));
}

/// Disposition de la bulle : plein écran, ou flottante (feuille du bas sur téléphone, sinon à
/// côté du maki du bord : côté, hauteur de son centre dans la vue, largeur de sa fenêtre).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_disposer(_: JNIEnv, _: JClass, flottante: jboolean, telephone: jboolean, droite: jboolean, y: jfloat, largeur: jfloat) {
    let d = if flottante == 0 { Disposition::Plein } else { Disposition::Flottante { telephone: telephone != 0, droite: droite != 0, y, largeur } };
    avec(|e| e.disposer(d));
}

/// La bulle flottante s'ouvre ou se ferme.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_montrer(_: JNIEnv, _: JClass, oui: jboolean) {
    avec(|e| e.montrer(oui != 0));
}

/// Un appui ailleurs peut-il fermer la bulle flottante ?
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_fermable(_: JNIEnv, _: JClass) -> jboolean {
    avec(|e| e.fermable()) as jboolean
}

/// Fichiers copiés depuis le sélecteur d'Android (chemins séparés par \u{1} ; « !nom » : refusé).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_pieces(mut env: JNIEnv, _: JClass, liste: JString) {
    let l = chaine(&mut env, &liste);
    avec(|e| e.discussion.ajouter_pieces(&l));
}

/// Notifications relevées sur les ordinateurs liés (fil à part de Java, bloquant quelques
/// secondes) : « titre\u{2}texte » séparées par \u{1} ; vide s'il n'y a rien.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_releve(env: JNIEnv, _: JClass) -> jstring {
    let mut v = catch_unwind(crate::liaison::relever).unwrap_or_default();
    // Le point régulier sur les notifications de cet appareil, s'il est dû (A4).
    let _ = catch_unwind(crate::ecoute::tour);
    // Avec le relevé : une version plus récente de l'app, cherchée une fois par jour au plus.
    v.extend(catch_unwind(crate::maj::ronde).ok().flatten());
    let s = v.iter().map(|(t, x)| format!("{}\u{2}{}", t.replace(['\u{1}', '\u{2}'], " "), x.replace(['\u{1}', '\u{2}'], " "))).collect::<Vec<_>>().join("\u{1}");
    env.new_string(s).map(|j| j.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// Une notification d'Android (service `Ecoute`, bloc A4) : paquet, nom de l'app, titre,
/// texte, catégorie (`Notification.category`, vide sinon).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_notification(mut env: JNIEnv, _: JClass, paquet: JString, app: JString, titre: JString, texte: JString, categorie: JString) {
    let v = [&paquet, &app, &titre, &texte, &categorie].map(|j| chaine(&mut env, j));
    let _ = catch_unwind(AssertUnwindSafe(|| crate::ecoute::recevoir(&v[0], &v[1], &v[2], &v[3], &v[4])));
}

/// Android donne-t-il l'accès aux notifications ? (dit à chaque retour à l'écran)
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_ecoute(_: JNIEnv, _: JClass, oui: jboolean) {
    crate::ecoute::regler_acces(oui != 0);
}

/// Android donne-t-il « l'accès à tous les fichiers » ? (bloc A5, dit à chaque retour à l'écran)
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_fichiers(_: JNIEnv, _: JClass, oui: jboolean) {
    crate::fichiers::regler_acces(oui != 0);
}

/// Dossier de projet choisi sur cette tablette (`Dossier.java`) ; vide : rien de choisi, « ! » :
/// l'accès aux fichiers n'a pas été donné.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_dossier(mut env: JNIEnv, _: JClass, chemin: JString) {
    let c = chaine(&mut env, &chemin);
    avec(|e| e.discussion.dossier_choisi(&c));
}

/// Attend au plus `ms` qu'un ordinateur lié fasse signe (bloc A3, fil du relevé de Java) ;
/// vrai s'il faut relever maintenant.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_veille(_: JNIEnv, _: JClass, ms: jni::sys::jlong) -> jboolean {
    let d = std::time::Duration::from_millis(ms.max(0) as u64);
    catch_unwind(|| crate::liaison::veille(d)).unwrap_or(true) as jboolean
}

/// Java a rangé (ou pas : `lieu` vide) un fichier reçu de `de` (`Sortie::Ranger`).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_range(mut env: JNIEnv, _: JClass, de: JString, nom: JString, lieu: JString) {
    let (de, nom, lieu) = (chaine(&mut env, &de), chaine(&mut env, &nom), chaine(&mut env, &lieu));
    let _ = catch_unwind(AssertUnwindSafe(|| crate::liaison::range(&de, &nom, &lieu)));
}

/// Texte copié lu par Java à la demande (`Sortie::LirePresse`) ; vide s'il n'y en a pas.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_presse(mut env: JNIEnv, _: JClass, texte: JString) {
    let t = zeroize::Zeroizing::new(chaine(&mut env, &texte));
    avec(|e| e.discussion.presse_lue(&t));
}

/// Cherche un code d'appairage dans une image de l'appareil photo (plan Y, niveaux de gris ;
/// `pas` : octets par ligne). Rend son texte, ou null. Appelé par `Scan.java` hors du fil de
/// l'interface ; ne touche pas à l'état de la bulle.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_qr(env: JNIEnv, _: JClass, gris: JByteArray, largeur: jint, hauteur: jint, pas: jint) -> jstring {
    let Ok(g) = env.convert_byte_array(&gris) else { return std::ptr::null_mut() };
    let (l, h, p) = (largeur.max(0) as usize, hauteur.max(0) as usize, pas.max(0) as usize);
    match catch_unwind(AssertUnwindSafe(|| crate::qr::lire(&g, l, h, p))) {
        Ok(Some(t)) => env.new_string(t).map(|j| j.into_raw()).unwrap_or(std::ptr::null_mut()),
        _ => std::ptr::null_mut(),
    }
}

/// Code QR lu (`Scan.java`) : la tablette rejoint l'ordinateur qui l'affiche.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_qrLu(mut env: JNIEnv, _: JClass, texte: JString) {
    let t = chaine(&mut env, &texte);
    avec(|e| e.discussion.qr_lu(&t));
}

/// Android n'a pas installé la mise à jour (`Installation.java`) : son message.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_majRefusee(mut env: JNIEnv, _: JClass, message: JString) {
    let m = chaine(&mut env, &message);
    let _ = catch_unwind(AssertUnwindSafe(|| crate::maj::refusee(&m)));
}

/// Dossier où Java copie les fichiers joints.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_dossierPieces(env: JNIEnv, _: JClass) -> jstring {
    let d = crate::dossier_pieces();
    let _ = std::fs::create_dir_all(&d);
    env.new_string(d.to_string_lossy()).map(|j| j.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// Dessine le maki du bord dans un tampon de largeur × hauteur × 4 ; délai avant l'image
/// suivante (ms ; −1 : aucune).
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_raantss18_lkatta_Natif_dessinerBord(env: JNIEnv, _: JClass, tampon: JByteBuffer, largeur: jint, hauteur: jint, droite: jboolean) -> jint {
    let (Ok(p), Ok(n)) = (env.get_direct_buffer_address(&tampon), env.get_direct_buffer_capacity(&tampon)) else { return -1 };
    if p.is_null() || n != (largeur.max(1) * hauteur.max(1) * 4) as usize {
        return -1;
    }
    // SAFETY : Java garde le tampon vivant pendant l'appel et n'y touche pas en même temps.
    let out = unsafe { std::slice::from_raw_parts_mut(p, n) };
    catch_unwind(AssertUnwindSafe(|| {
        let mut g = ETAT.lock().unwrap_or_else(|e| e.into_inner());
        g.as_mut().map(|e| e.dessiner_bord(out, largeur.max(1) as u32, hauteur.max(1) as u32, droite != 0)).unwrap_or(-1)
    }))
    .unwrap_or(-1)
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
